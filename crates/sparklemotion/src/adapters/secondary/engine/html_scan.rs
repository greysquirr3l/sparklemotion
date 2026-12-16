//! A cheap pass over HTML source that runs before the real parser, so a hostile document is
//! turned away before Blitz allocates a tree for it.
//!
//! The scan is a tag tokenizer, not an HTML parser. It counts the nodes the parser will
//! make, tracks element nesting, counts attributes per tag, and runs the CSS scan over
//! `<style>` content. It stops at the first limit it sees cross.
//!
//! It must never reject a document the parser would accept within the same limits, so where
//! the real tree is smaller than the tag stream it errs on the side of counting less:
//!
//! - elements with optional end tags (`p`, `li`, `td` and friends) and `html`, `head`, `body`
//!   do not deepen the nesting, because the parser closes them implicitly;
//! - the nesting starts at 2, for the `html` and `body` the parser always supplies;
//! - a doctype is not a node, because the parser drops it;
//! - a text run that the parser merges into the text node before it is not a node of its own,
//!   which is what happens when only an end tag the parser ignores separates the two.
//!
//! A start tag that ends in `/>` closes nothing in HTML unless the element is void or sits in
//! `SVG` or `MathML`, so `<div/>` deepens the nesting like `<div>`. Inside `svg` and `math` the
//! slash is honoured, except for the tags that break out of foreign content.
//!
//! The tree check after parsing (`dom_check`) is exact and has the last word; this pass exists
//! to bound the memory a document can make the parser use before that check runs. It also
//! reads `<iframe srcdoc>` values as nested documents, because Blitz parses them into
//! sub-documents the tree check does not enter.
//!
//! The scan also removes what Blitz panics on. An attribute that holds a URL Blitz cannot
//! resolve against the base (`src="http://["`) is renamed to `data-sparklemotion-refused`, and an
//! `@import` with no usable target inside `<style>` becomes an unknown at-rule. Both come back
//! as edits plus a typed error, so the rest of the document renders. The scan decodes only the
//! character references it knows, so a URL written with an exotic named reference can still get
//! through; the engine then panics, and `guard::contain` turns that into an error.

use blitz_traits::net::Url;

use super::attr_text::{decode_entities, encode_attribute};
use super::css_lengths::clamp_css_lengths;
use super::css_scan::scan_css;
use super::edit::{Edit, apply, shift};
use super::html_lengths::clamp_attribute;
use super::limits::{Exceeded, LimitKind, Limits, widen};
use super::loader::{LoadError, shorten};
use super::selector_work::SelectorWork;

/// Blitz stops loading nested documents at this depth, so the scan does not need to go deeper.
const MAX_SRCDOC_DEPTH: usize = 10;

/// Attributes whose value Blitz resolves as a URL, now or when the element is activated.
pub(super) const URL_ATTRIBUTES: &[&[u8]] = &[
    b"href",
    b"src",
    b"action",
    b"formaction",
    b"poster",
    b"data",
    b"background",
];

/// What an attribute is renamed to when its URL cannot be resolved.
const REFUSED_ATTRIBUTE: &str = "data-sparklemotion-refused";

/// Replaces `style` in a foreign `<style>` that holds markup, so it is an unknown element.
const RENAMED_STYLE: &str = "sparklemotion-x";

/// Elements that leave `SVG` or `MathML` content when they start, so a `/` on them does not close
/// anything.
const BREAKOUT: &[&[u8]] = &[
    b"b",
    b"big",
    b"blockquote",
    b"body",
    b"br",
    b"center",
    b"code",
    b"dd",
    b"div",
    b"dl",
    b"dt",
    b"em",
    b"embed",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"hr",
    b"i",
    b"img",
    b"li",
    b"listing",
    b"menu",
    b"meta",
    b"nobr",
    b"ol",
    b"p",
    b"pre",
    b"ruby",
    b"s",
    b"small",
    b"span",
    b"strong",
    b"strike",
    b"sub",
    b"sup",
    b"table",
    b"tt",
    b"u",
    b"ul",
    b"var",
    b"font",
];

const VOID: &[&[u8]] = &[
    b"area",
    b"base",
    b"basefont",
    b"bgsound",
    b"br",
    b"col",
    b"embed",
    b"frame",
    b"hr",
    b"img",
    b"input",
    b"keygen",
    b"link",
    b"meta",
    b"param",
    b"source",
    b"track",
    b"wbr",
];

/// Elements the parser closes on its own or that exist exactly once, so counting their end
/// tags would only add false depth.
const DEPTH_NEUTRAL: &[&[u8]] = &[
    b"html",
    b"head",
    b"body",
    b"p",
    b"li",
    b"dt",
    b"dd",
    b"tr",
    b"td",
    b"th",
    b"thead",
    b"tbody",
    b"tfoot",
    b"option",
    b"optgroup",
    b"rt",
    b"rp",
    b"colgroup",
    b"caption",
    b"a",
    b"button",
    b"form",
    b"nobr",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
];

/// Elements whose content is text up to the matching end tag.
const RAW_TEXT: &[&[u8]] = &[
    b"script",
    b"style",
    b"textarea",
    b"title",
    b"xmp",
    b"iframe",
    b"noembed",
    b"noframes",
    b"plaintext",
];

fn is_any(name: &[u8], list: &[&[u8]]) -> bool {
    list.iter().any(|item| name.eq_ignore_ascii_case(item))
}

/// What a scan that crossed no limit found to cut out.
#[derive(Debug, Default)]
pub(super) struct HtmlReport {
    /// Edits for the source text, sorted and not overlapping.
    pub(super) edits: Vec<Edit>,
    /// One error per value that was cut out.
    pub(super) refused: Vec<LoadError>,
    /// The summed selector weight of every `<style>` in the document, `srcdoc` documents
    /// included.
    pub(super) selector_work: SelectorWork,
}

/// Measures `html` against the document limits and finds what to cut out. `Ok` means the scan
/// found no crossing, not that the document is valid. `base` is what URLs resolve against.
pub(super) fn scan_html(html: &str, limits: &Limits, base: &Url) -> Result<HtmlReport, Exceeded> {
    let mut nodes = 0;
    scan_document(html, limits, base, &mut nodes, 0)
}

fn scan_document(
    html: &str,
    limits: &Limits,
    base: &Url,
    nodes: &mut usize,
    nesting: usize,
) -> Result<HtmlReport, Exceeded> {
    Tokenizer {
        bytes: html.as_bytes(),
        at: 0,
        limits,
        base,
        nodes,
        depth: 2,
        columns: 0,
        spanned: Vec::new(),
        foreign: Vec::new(),
        text_pending: false,
        nesting,
        report: HtmlReport::default(),
    }
    .run()
}

/// What a start tag's attributes say that the scan acts on.
struct TagAttributes {
    /// The tag ended in `/>`.
    slash: bool,
    /// The decoded `srcdoc` of an iframe, with the span of the attribute name.
    srcdoc: Option<(String, (usize, usize))>,
    colspan: usize,
    rowspan: usize,
}

/// The comment states of the HTML5 tokenizer.
#[derive(Clone, Copy)]
enum CommentState {
    Start,
    StartDash,
    Body,
    LessThan,
    LessThanBang,
    LessThanBangDash,
    EndDash,
    End,
    EndBang,
}

/// Where a comment whose `<!--` ends at `from` ends: the index after the closing `>`, or the
/// end of the input. This follows the comment states of the HTML5 tokenizer, including the
/// abrupt closes (`<!-->`, `<!--->`), `--!>`, and a `<!--` inside a comment, which the
/// tokenizer reads as the start of a closing run.
pub(super) fn comment_end(bytes: &[u8], from: usize) -> usize {
    use CommentState as S;
    let mut state = S::Start;
    let mut at = from;
    while let Some(&c) = bytes.get(at) {
        // `consumed` false switches state and reads the same character again.
        let (next, consumed) = match state {
            S::Start => match c {
                b'>' => return at + 1,
                b'-' => (S::StartDash, true),
                _ => (S::Body, false),
            },
            S::StartDash => match c {
                b'>' => return at + 1,
                b'-' => (S::End, true),
                _ => (S::Body, false),
            },
            S::Body => match c {
                b'<' => (S::LessThan, true),
                b'-' => (S::EndDash, true),
                _ => (S::Body, true),
            },
            S::LessThan => match c {
                b'!' => (S::LessThanBang, true),
                b'<' => (S::LessThan, true),
                _ => (S::Body, false),
            },
            S::LessThanBang => match c {
                b'-' => (S::LessThanBangDash, true),
                _ => (S::Body, false),
            },
            S::LessThanBangDash => match c {
                b'-' => (S::End, true),
                _ => (S::EndDash, false),
            },
            S::EndDash => match c {
                b'-' => (S::End, true),
                _ => (S::Body, false),
            },
            S::End => match c {
                b'>' => return at + 1,
                b'!' => (S::EndBang, true),
                b'-' => (S::End, true),
                _ => (S::Body, false),
            },
            S::EndBang => match c {
                b'>' => return at + 1,
                b'-' => (S::EndDash, true),
                _ => (S::Body, false),
            },
        };
        state = next;
        if consumed {
            at += 1;
        }
    }
    bytes.len()
}

/// True when `bytes` has `tag` (lower case, no `<`) at `at`, followed by whitespace, `/` or `>`.
fn tag_at(bytes: &[u8], at: usize, tag: &[u8]) -> bool {
    bytes
        .get(at..at + tag.len())
        .is_some_and(|w| w.eq_ignore_ascii_case(tag))
        && bytes
            .get(at + tag.len())
            .is_some_and(|c| c.is_ascii_whitespace() || matches!(c, b'/' | b'>'))
}

/// Where the content of a `<script>` that starts at `from` ends: the index of the `</script` that
/// closes it, or the end of the input. The tokenizer does not end a script at the first
/// `</script`: after `<!--` the script is "escaped", a `<script` inside it opens a second level
/// where `</script` only closes that level, and `-->` leaves both. Ending early would let the
/// scan read as markup what the parser reads as script text, which is safe, but ending late is
/// not: the scan must not skip a `</script>` the parser acts on.
pub(super) fn script_end(bytes: &[u8], from: usize) -> usize {
    #[derive(Clone, Copy, PartialEq)]
    enum Level {
        Plain,
        Escaped,
        Double,
    }
    let mut level = Level::Plain;
    let mut at = from;
    while at < bytes.len() {
        let rest = bytes.get(at..).unwrap_or_default();
        match level {
            Level::Plain => {
                if rest.starts_with(b"<!--") {
                    // The dashes of `<!--` count towards a `-->`, so `<!-->` leaves at once.
                    level = Level::Escaped;
                    at += 2;
                    continue;
                }
                if rest.first() == Some(&b'<')
                    && bytes.get(at + 1) == Some(&b'/')
                    && tag_at(bytes, at + 2, b"script")
                {
                    return at;
                }
            }
            Level::Escaped | Level::Double => {
                if rest.starts_with(b"-->") {
                    level = Level::Plain;
                    at += 3;
                    continue;
                }
                if rest.first() == Some(&b'<') {
                    if level == Level::Escaped && tag_at(bytes, at + 1, b"script") {
                        level = Level::Double;
                    } else if bytes.get(at + 1) == Some(&b'/') && tag_at(bytes, at + 2, b"script") {
                        if level == Level::Double {
                            level = Level::Escaped;
                        } else {
                            return at;
                        }
                    }
                }
            }
        }
        at += 1;
    }
    bytes.len()
}

/// True when `value` is a URL Blitz can resolve against `base`.
pub(super) fn url_resolves(value: &str, base: &Url) -> bool {
    base.join(value).is_ok()
}

/// An attribute value and where it sits in the source, so the scan can rewrite it in place.
struct AttributeValue<'a> {
    text: &'a str,
    value_at: (usize, usize),
}

/// The most foreign elements the scan tracks at once.
const FOREIGN_STACK_MAX: usize = 256;

/// The namespace of an open element the scan tracks inside foreign content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Namespace {
    Svg,
    Math,
    /// An HTML element opened inside an integration point.
    Html,
}

/// An open element, for the rules that depend on what the current node is.
#[derive(Debug, Clone, Copy)]
struct ForeignElement<'a> {
    name: &'a [u8],
    namespace: Namespace,
    /// An HTML integration point (`foreignObject`, `desc`, `title` in `svg`; `mi`, `mo`, `mn`,
    /// `ms`, `mtext` in `math`): its children are read as HTML.
    integration: bool,
}

struct Tokenizer<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: &'a Limits,
    base: &'a Url,
    /// Shared with nested `srcdoc` documents, so one document cannot hide its size in them.
    nodes: &'a mut usize,
    depth: usize,
    /// Columns the current table row spans, summed over the `colspan` of its cells.
    columns: usize,
    /// For each open `table`, the `colspan` summed over its cells that have a `rowspan`.
    spanned: Vec<usize>,
    /// Open `svg` and `math` elements, where a trailing `/` does close an element.
    foreign: Vec<ForeignElement<'a>>,
    /// Whether the parser may merge the next text run into a text node it already has, so the
    /// run is not a node of its own.
    text_pending: bool,
    /// How many `srcdoc` levels deep this tokenizer is.
    nesting: usize,
    report: HtmlReport,
}

impl<'a> Tokenizer<'a> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at.saturating_add(ahead)).copied()
    }

    fn count_node(&mut self) -> Result<(), Exceeded> {
        *self.nodes = self.nodes.saturating_add(1);
        self.limits.check(LimitKind::NodeCount, widen(*self.nodes))
    }

    fn run(mut self) -> Result<HtmlReport, Exceeded> {
        while self.at < self.bytes.len() {
            if self.peek(0) == Some(b'<') {
                self.markup()?;
            } else {
                self.text()?;
            }
        }
        self.report.edits.sort_by_key(|e| e.start);
        Ok(self.report)
    }

    /// A text run counts as one node when it holds anything but whitespace.
    ///
    /// The parser merges a text run into the text node before it when nothing but an ignored
    /// end tag separates them, so a run that follows an end tag is not a node of its own and
    /// is not counted as one.
    fn text(&mut self) -> Result<(), Exceeded> {
        let mut visible = false;
        while let Some(c) = self.peek(0) {
            if c == b'<' {
                break;
            }
            visible |= !c.is_ascii_whitespace();
            self.at += 1;
        }
        // The parser may merge this run into the text node before it, when nothing but an
        // ignored end tag separates them. A run that follows one is not a node of its own.
        let merged = self.text_pending;
        self.text_pending = true;
        if visible && !merged {
            self.count_node()
        } else {
            Ok(())
        }
    }

    fn markup(&mut self) -> Result<(), Exceeded> {
        match self.peek(1) {
            Some(b'!') if self.starts_with_at(2, b"--") => {
                // A comment ends where the HTML5 tokenizer ends it, which is not always at a
                // `-->`: `<!-->` and `<!--->` are whole comments, and `--!>` closes one. One
                // with no end runs to the end of the input, as it does for the parser. The
                // scan must agree, or it skips markup the parser then builds.
                self.at = comment_end(self.bytes, self.at + 4);
                // A comment is a node of the tree, so the text after it is a node of its own.
                self.text_pending = false;
                self.count_node()
            }
            // `<![CDATA[` is a section that ends at `]]>` when the current node is foreign, and
            // a bogus comment that ends at the first `>` everywhere else.
            Some(b'!') if self.starts_with_at(2, b"[CDATA[") && self.cdata_allowed() => {
                self.at += 9;
                self.skip_past(b"]]>");
                // A CDATA section is a node of the tree, so the text after it is a node of its own.
                self.text_pending = false;
                self.count_node()
            }
            // The parser drops a doctype and ignores one that comes after the content, so a
            // doctype is never a node of the tree. The text after one that the parser ignores
            // is in the same place as the text before it.
            Some(b'!') if self.is_doctype() => {
                // The doctype ends at the first `>`, even inside a quoted identifier.
                self.skip_past(b">");
                Ok(())
            }
            Some(b'!' | b'?') => {
                self.skip_past(b">");
                // A bogus comment is a node of the tree, so the text after it is a node of its
                // own.
                self.text_pending = false;
                self.count_node()
            }
            Some(b'/') if self.peek(2).is_some_and(|c| c.is_ascii_alphabetic()) => {
                self.end_tag();
                Ok(())
            }
            // `</>` is dropped; `</` and anything but a letter after it is a bogus comment that
            // runs to the next `>`, so a tag inside it is not a tag.
            Some(b'/') if self.peek(2) == Some(b'>') => {
                self.at += 3;
                Ok(())
            }
            Some(b'/') if self.peek(2).is_some() => {
                self.skip_past(b">");
                self.count_node()
            }
            Some(c) if c.is_ascii_alphabetic() => self.start_tag(),
            _ => {
                // A lone `<` is text.
                self.at += 1;
                Ok(())
            }
        }
    }

    fn starts_with_at(&self, ahead: usize, needle: &[u8]) -> bool {
        let from = self.at.saturating_add(ahead);
        self.bytes
            .get(from..from.saturating_add(needle.len()))
            .is_some_and(|window| window == needle)
    }

    /// True when the markup at the cursor is a doctype, which the tokenizer reads whatever its
    /// case.
    fn is_doctype(&self) -> bool {
        self.bytes
            .get(self.at..self.at.saturating_add(9))
            .is_some_and(|window| window.eq_ignore_ascii_case(b"<!doctype"))
    }

    /// Moves past the next occurrence of `needle`, or to the end of the input.
    fn skip_past(&mut self, needle: &[u8]) {
        while self.at < self.bytes.len() {
            if self.starts_with_at(0, needle) {
                self.at += needle.len();
                return;
            }
            self.at += 1;
        }
    }

    fn name(&mut self) -> &'a [u8] {
        let start = self.at;
        while self
            .peek(0)
            .is_some_and(|c| !c.is_ascii_whitespace() && !matches!(c, b'/' | b'>' | b'='))
        {
            self.at += 1;
        }
        self.bytes.get(start..self.at).unwrap_or_default()
    }

    /// True when the content of the `<style>` just opened, up to the first `</style`, holds
    /// markup other than the `<![CDATA[` that SVG wraps around a stylesheet.
    fn style_holds_markup(&self) -> bool {
        let rest = self.bytes.get(self.at..).unwrap_or_default();
        let end = rest
            .windows(7)
            .position(|window| {
                window.starts_with(b"</")
                    && window
                        .get(2..)
                        .is_some_and(|w| w.eq_ignore_ascii_case(b"style"))
            })
            .unwrap_or(rest.len());
        let content = rest.get(..end).unwrap_or_default();
        let mut i = 0;
        while let Some(&c) = content.get(i) {
            if c == b'<' {
                if content
                    .get(i..)
                    .is_some_and(|r| r.starts_with(b"<![CDATA["))
                {
                    i += 9;
                    continue;
                }
                return true;
            }
            i += 1;
        }
        false
    }

    /// True while the current open element is a foreign (`svg` or `math`) one that is not an
    /// HTML integration point, so tags are read with the foreign-content rules.
    fn in_foreign_content(&self) -> bool {
        self.foreign
            .last()
            .is_some_and(|top| top.namespace != Namespace::Html && !top.integration)
    }

    /// True when the tokenizer would read `<![CDATA[` as a CDATA section: the current node is a
    /// foreign element, which includes an integration point that has no HTML child open. In
    /// HTML it is a bogus comment that ends at the first `>`.
    fn cdata_allowed(&self) -> bool {
        self.foreign
            .last()
            .is_some_and(|top| top.namespace != Namespace::Html)
    }

    /// Pops the foreign elements the parser pops when an HTML tag breaks out of foreign content.
    fn leave_foreign_content(&mut self) {
        while self.in_foreign_content() {
            self.foreign.pop();
        }
    }

    /// Records an open element for the foreign-content rules. `closed` is true for a void
    /// element or one closed by `/>`.
    fn foreign_start(&mut self, name: &'a [u8], closed: bool) {
        if closed || self.foreign.len() >= FOREIGN_STACK_MAX {
            return;
        }
        let root = is_any(name, &[b"svg", b"math"]);
        let html_context = self
            .foreign
            .last()
            .is_none_or(|top| top.namespace == Namespace::Html || top.integration);
        let element = if html_context {
            if root {
                ForeignElement {
                    name,
                    namespace: if name.eq_ignore_ascii_case(b"math") {
                        Namespace::Math
                    } else {
                        Namespace::Svg
                    },
                    integration: false,
                }
            } else if self.foreign.is_empty() {
                return;
            } else {
                ForeignElement {
                    name,
                    namespace: Namespace::Html,
                    integration: false,
                }
            }
        } else {
            // An element in foreign content belongs to the namespace of the current node, so
            // `<math><svg>` holds a MathML element called `svg`.
            let namespace = self
                .foreign
                .last()
                .map_or(Namespace::Svg, |top| top.namespace);
            let integration = if namespace == Namespace::Math {
                is_any(name, &[b"mi", b"mo", b"mn", b"ms", b"mtext"])
            } else {
                is_any(name, &[b"foreignobject", b"desc", b"title"])
            };
            ForeignElement {
                name,
                namespace,
                integration,
            }
        };
        self.foreign.push(element);
    }

    /// An end tag. In HTML content it closes the nearest open HTML element of its name, and one
    /// that matches nothing is ignored. In foreign content it closes the nearest open element of
    /// its name, and again one that matches nothing is ignored (`<svg></math>` is still inside
    /// the `svg`).
    fn foreign_end(&mut self, name: &[u8]) {
        let html = self
            .foreign
            .last()
            .is_some_and(|top| top.namespace == Namespace::Html);
        let found = self.foreign.iter().rposition(|open| {
            open.name.eq_ignore_ascii_case(name) && (!html || open.namespace == Namespace::Html)
        });
        if let Some(open) = found {
            self.foreign.truncate(open);
        }
    }

    fn end_tag(&mut self) {
        self.at += 2;
        let name = self.name();
        self.foreign_end(name);
        if name.eq_ignore_ascii_case(b"table") {
            self.spanned.pop();
        }
        if !is_any(name, DEPTH_NEUTRAL) {
            self.depth = self.depth.saturating_sub(1).max(2);
        }
        // An end tag the parser ignores leaves the text after it in the same place as the text
        // before it, and the parser merges the two into one text node. A run that follows an
        // end tag is therefore not a node of its own.
        self.text_pending = true;
        self.skip_past(b">");
    }

    fn start_tag(&mut self) -> Result<(), Exceeded> {
        self.at += 1;
        let name_start = self.at;
        let mut name = self.name();
        let name_end = self.at;
        self.count_node()?;
        // An element sits between the text around it, so the text after it is a node of its own.
        self.text_pending = false;
        let TagAttributes {
            slash,
            srcdoc,
            colspan,
            rowspan,
        } = self.attributes(name)?;
        self.count_table_columns(name, colspan, rowspan)?;
        let is_root_of_foreign = is_any(name, &[b"svg", b"math"]);
        if is_any(name, BREAKOUT) {
            self.leave_foreign_content();
        }
        // Whether this tag is read with the foreign-content rules, which is decided by what is
        // open before it.
        let in_foreign = self.in_foreign_content();
        // The HTML parser ignores a trailing `/` on an element that is not void, so `<div/>` is
        // an open div. Only inside foreign content does it close the element.
        let closed_by_slash = slash && (in_foreign || is_root_of_foreign);
        let void = is_any(name, VOID);
        // A `<style>` in foreign content takes the text of all its children as its stylesheet,
        // so markup inside it splits the CSS where this scan cannot follow. Such an element is
        // renamed, and what it holds stops being CSS.
        let renamed = in_foreign
            && !closed_by_slash
            && name.eq_ignore_ascii_case(b"style")
            && self.style_holds_markup();
        if renamed {
            self.report
                .edits
                .push(Edit::fixed(name_start, name_end, RENAMED_STYLE));
            name = RENAMED_STYLE.as_bytes();
        }
        self.foreign_start(name, void || closed_by_slash);
        if !(void || closed_by_slash || is_any(name, DEPTH_NEUTRAL)) {
            self.depth = self.depth.saturating_add(1);
            self.limits.check(LimitKind::DomDepth, widen(self.depth))?;
        }
        if let Some((doc, name_at)) = srcdoc
            && self.nesting < MAX_SRCDOC_DEPTH
        {
            let nested = scan_document(&doc, self.limits, self.base, self.nodes, self.nesting + 1)?;
            self.report.selector_work = self.report.selector_work.plus(nested.selector_work);
            if !nested.edits.is_empty() {
                // Edits inside an entity-encoded value cannot be mapped back, so the nested
                // document is dropped whole.
                self.refuse_attribute(name_at, nested.refused.into_iter().next());
            }
        }
        if !closed_by_slash && is_any(name, RAW_TEXT) {
            if in_foreign {
                // Inside `svg` and `math` the HTML parser does not switch to raw text: tags in
                // a `<style>` are tags. Skipping the content as text would hide a `<link>` or
                // `<img>` from this scan, so it is tokenised as markup, and a `<style>` also
                // has its content measured as CSS.
                if !renamed && name.eq_ignore_ascii_case(b"style") {
                    self.measure_style_ahead(name)?;
                }
            } else {
                self.raw_text(name)?;
            }
        }
        Ok(())
    }

    /// Holds a table to the column limit. Blitz lays a table out with `u16` column and row
    /// counters, and a cell with a `rowspan` keeps its columns occupied in every later row, so
    /// the columns of all such cells add up across rows. A row wider than the limit, and a
    /// table whose rowspan cells together are wider than it, are refused before they are built.
    /// The sum is taken over every cell with `rowspan` above 1, wherever it sits, which
    /// over-counts a table with many short row spans and never under-counts.
    fn count_table_columns(
        &mut self,
        name: &[u8],
        colspan: usize,
        rowspan: usize,
    ) -> Result<(), Exceeded> {
        if name.eq_ignore_ascii_case(b"table") {
            self.spanned.push(0);
        } else if is_any(name, &[b"td", b"th"]) {
            self.columns = self.columns.saturating_add(colspan);
            if rowspan > 1
                && let Some(top) = self.spanned.last_mut()
            {
                *top = top.saturating_add(colspan);
            }
            let held = self.spanned.last().copied().unwrap_or(0);
            self.limits
                .check(LimitKind::TableColumns, widen(self.columns.max(held)))?;
        } else if name.eq_ignore_ascii_case(b"tr") {
            self.columns = 0;
        }
        Ok(())
    }

    /// Cuts an attribute out by renaming it, and keeps the error for the report.
    fn refuse_attribute(&mut self, name_at: (usize, usize), error: Option<LoadError>) {
        self.report
            .edits
            .push(Edit::fixed(name_at.0, name_at.1, REFUSED_ATTRIBUTE));
        if let Some(error) = error {
            self.report.refused.push(error);
        }
    }

    /// Reads attributes up to the `>` that closes the tag. Returns whether the tag ended in
    /// `/>`, the decoded `srcdoc` value of an iframe with the span of its name, and the
    /// `colspan` of a table cell.
    fn attributes(&mut self, tag: &[u8]) -> Result<TagAttributes, Exceeded> {
        let is_iframe = is_any(tag, &[b"iframe"]);
        let mut count = 0_usize;
        let mut srcdoc = None;
        let mut slash = false;
        let mut colspan = 1_usize;
        let mut rowspan = 1_usize;
        while let Some(c) = self.peek(0) {
            match c {
                b'>' => {
                    self.at += 1;
                    return Ok(TagAttributes {
                        slash,
                        srcdoc,
                        colspan,
                        rowspan,
                    });
                }
                b'/' => {
                    slash = self.peek(1) == Some(b'>');
                    self.at += 1;
                }
                c if c.is_ascii_whitespace() => self.at += 1,
                _ => {
                    slash = false;
                    count += 1;
                    self.limits.check(LimitKind::AttributeCount, widen(count))?;
                    let name_start = self.at;
                    // A `=` where a name should start is part of the name, not the start of
                    // a value (`<a="<img src=x>` is an attribute called `="<img` and one
                    // called `src`).
                    if c == b'=' {
                        self.at += 1;
                    }
                    let rest = self.name();
                    let attr_name = if c == b'=' {
                        self.bytes.get(name_start..self.at).unwrap_or(rest)
                    } else {
                        rest
                    };
                    let name_at = (name_start, self.at);
                    let value = self.attribute_value();
                    if attr_name.eq_ignore_ascii_case(b"style")
                        && let Some(style) = value.as_ref()
                    {
                        self.limits
                            .check(LimitKind::InlineStyleBytes, widen(style.text.len()))?;
                        self.clamp_value(style, clamp_css_lengths)?;
                    } else if let Some(length) = value.as_ref() {
                        self.clamp_value(length, |text| Ok(clamp_attribute(tag, attr_name, text)))?;
                    }
                    if attr_name.eq_ignore_ascii_case(b"colspan")
                        && let Some(raw) = value.as_ref()
                    {
                        // A `colspan` that is not a number counts as one, as the HTML spec
                        // says, and a value that does not fit a column count is refused with
                        // the row.
                        colspan = decode_entities(raw.text)
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|n| *n > 0)
                            .unwrap_or(1);
                    }
                    if attr_name.eq_ignore_ascii_case(b"rowspan")
                        && let Some(raw) = value.as_ref()
                    {
                        rowspan = decode_entities(raw.text)
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .filter(|n| *n > 0)
                            .unwrap_or(1);
                    }
                    if is_iframe && attr_name.eq_ignore_ascii_case(b"srcdoc") {
                        srcdoc = value.map(|v| (decode_entities(v.text), v.value_at));
                    } else if is_any(attr_name, URL_ATTRIBUTES)
                        && let Some(raw) = value.as_ref()
                    {
                        let decoded = decode_entities(raw.text);
                        if !url_resolves(&decoded, self.base) {
                            let error = LoadError::Unresolvable {
                                url: shorten(&decoded),
                            };
                            self.refuse_attribute(name_at, Some(error));
                        }
                    }
                }
            }
        }
        Ok(TagAttributes {
            slash,
            srcdoc,
            colspan,
            rowspan,
        })
    }

    /// Clamps the lengths in an attribute value with `clamp`, which returns the edits for the
    /// text it is given. A length too large for float layout makes Parley abort while it breaks
    /// a line, so it is clamped to what the layout engine can carry, as a browser would.
    ///
    /// Blitz sees the value after the parser has decoded its character references, so a value
    /// that has any (`width="&#52;0000000"`) is clamped as decoded and put back whole, encoded.
    /// A value without any is edited in place, at the number and nothing else.
    fn clamp_value(
        &mut self,
        value: &AttributeValue<'_>,
        clamp: impl Fn(&str) -> Result<Vec<Edit>, Exceeded>,
    ) -> Result<(), Exceeded> {
        let (start, end) = value.value_at;
        if !value.text.contains('&') {
            let edits = clamp(value.text)?;
            self.report.edits.extend(shift(edits, start));
            return Ok(());
        }
        let decoded = decode_entities(value.text);
        let edits = clamp(&decoded)?;
        if !edits.is_empty() {
            let clamped = apply(&decoded, &edits);
            self.report
                .edits
                .push(Edit::owned(start, end, encode_attribute(&clamped)));
        }
        Ok(())
    }

    /// Reads `= value` if present. The value is returned only as text, never interpreted.
    fn attribute_value(&mut self) -> Option<AttributeValue<'a>> {
        while self.peek(0).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        if self.peek(0) != Some(b'=') {
            return None;
        }
        self.at += 1;
        while self.peek(0).is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        let (start, end);
        if let Some(quote @ (b'"' | b'\'')) = self.peek(0) {
            self.at += 1;
            start = self.at;
            while self.peek(0).is_some_and(|c| c != quote) {
                self.at += 1;
            }
            end = self.at;
            if self.peek(0).is_some() {
                self.at += 1;
            }
        } else {
            start = self.at;
            while self
                .peek(0)
                .is_some_and(|c| !c.is_ascii_whitespace() && c != b'>')
            {
                self.at += 1;
            }
            end = self.at;
        }
        let text = self
            .bytes
            .get(start..end)
            .and_then(|b| std::str::from_utf8(b).ok())?;
        Some(AttributeValue {
            text,
            value_at: (start, end),
        })
    }

    /// Measures the content after a `<style>` start tag as CSS without moving past it.
    fn measure_style_ahead(&mut self, name: &[u8]) -> Result<(), Exceeded> {
        let resume = self.at;
        let result = self.raw_text(name);
        self.at = resume;
        result
    }

    /// Skips element content that is text, measuring it as CSS when it is a stylesheet.
    fn raw_text(&mut self, name: &[u8]) -> Result<(), Exceeded> {
        let start = self.at;
        if name.eq_ignore_ascii_case(b"script") {
            self.at = script_end(self.bytes, self.at);
        } else {
            loop {
                if self.at >= self.bytes.len() {
                    break;
                }
                if self.peek(0) == Some(b'<')
                    && self.peek(1) == Some(b'/')
                    && self
                        .bytes
                        .get(self.at + 2..self.at + 2 + name.len())
                        .is_some_and(|w| w.eq_ignore_ascii_case(name))
                {
                    break;
                }
                self.at += 1;
            }
        }
        if name.eq_ignore_ascii_case(b"style")
            && let Some(css) = self
                .bytes
                .get(start..self.at)
                .and_then(|b| std::str::from_utf8(b).ok())
        {
            let sheet = scan_css(css, self.limits, self.base)?;
            self.report.selector_work = self.report.selector_work.plus(sheet.selector_work);
            self.report.edits.extend(shift(sheet.edits, start));
            self.report.refused.extend(
                sheet
                    .refused
                    .iter()
                    .map(|t| LoadError::Unresolvable { url: shorten(t) }),
            );
        }
        Ok(())
    }
}
