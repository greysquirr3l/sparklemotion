//! A cheap pass over HTML source that runs before the real parser, so a hostile document is
//! turned away before Blitz allocates a tree for it.
//!
//! The scan is a tag tokenizer, not an HTML parser. It counts the nodes the parser will
//! make, tracks element nesting, counts attributes per tag, and runs the CSS scan over
//! `<style>` content. It stops at the first limit it sees cross.
//!
//! It keeps the stack of open elements the parser keeps, with the namespace each element
//! is in, because that is what decides where a tag is read. A tag inside `svg` or `math`
//! is read with the foreign-content rules, where the elements hold markup and not text, so
//! a URL written in what looks like a raw-text element there is a URL the parser builds and
//! the scan has to see. The end tags follow the parser's own rules, so the stack ends up
//! where the parser's stack is. A stack that grows past the limit is read as foreign
//! content from there on, which is the safe direction: the scan sees markup the parser
//! may build.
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

/// The elements that end a scope, so a search for an element in scope stops at them.
const SCOPE_MARKERS: &[&[u8]] = &[
    b"applet",
    b"caption",
    b"html",
    b"marquee",
    b"object",
    b"select",
    b"table",
    b"td",
    b"template",
    b"th",
];

/// The elements that end the list item scope, which is the default scope and these.
const LIST_SCOPE_MARKERS: &[&[u8]] = &[b"ol", b"ul"];

/// The elements that end the button scope, which is the default scope and this one.
const BUTTON_SCOPE_MARKERS: &[&[u8]] = &[b"button"];

/// The elements that end the table scope.
const TABLE_SCOPE_MARKERS: &[&[u8]] = &[b"html", b"table", b"template"];

/// The elements the parser closes on its own, as the implied end tags do.
const CURSORY_IMPLIED_END: &[&[u8]] = &[
    b"dd",
    b"dt",
    b"li",
    b"option",
    b"optgroup",
    b"p",
    b"rb",
    b"rp",
    b"rt",
    b"rtc",
];

/// The headings, which close each other.
const HEADINGS: &[&[u8]] = &[b"h1", b"h2", b"h3", b"h4", b"h5", b"h6"];

/// The end tags that close a block element of the same name.
const BLOCK_END: &[&[u8]] = &[
    b"address",
    b"applet",
    b"article",
    b"aside",
    b"blockquote",
    b"button",
    b"center",
    b"details",
    b"dialog",
    b"dir",
    b"div",
    b"dl",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"header",
    b"hgroup",
    b"listing",
    b"main",
    b"marquee",
    b"menu",
    b"nav",
    b"object",
    b"ol",
    b"pre",
    b"search",
    b"section",
    b"select",
    b"summary",
    b"ul",
];

/// The end tags the adoption agency closes.
const FORMATTING_END: &[&[u8]] = &[
    b"a", b"b", b"big", b"code", b"em", b"font", b"i", b"nobr", b"s", b"small", b"strike",
    b"strong", b"tt", b"u",
];

/// The elements in the special category, which stop the search for an element to close.
const SPECIAL: &[&[u8]] = &[
    b"address",
    b"applet",
    b"area",
    b"article",
    b"aside",
    b"base",
    b"basefont",
    b"bgsound",
    b"blockquote",
    b"body",
    b"br",
    b"button",
    b"caption",
    b"center",
    b"col",
    b"colgroup",
    b"dd",
    b"details",
    b"dir",
    b"div",
    b"dl",
    b"dt",
    b"embed",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"form",
    b"frame",
    b"frameset",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"head",
    b"header",
    b"hgroup",
    b"hr",
    b"html",
    b"iframe",
    b"img",
    b"input",
    b"isindex",
    b"li",
    b"link",
    b"listing",
    b"main",
    b"marquee",
    b"menu",
    b"meta",
    b"nav",
    b"noembed",
    b"noframes",
    b"noscript",
    b"object",
    b"ol",
    b"p",
    b"param",
    b"plaintext",
    b"pre",
    b"script",
    b"section",
    b"select",
    b"source",
    b"style",
    b"summary",
    b"table",
    b"tbody",
    b"td",
    b"template",
    b"textarea",
    b"tfoot",
    b"th",
    b"thead",
    b"title",
    b"tr",
    b"track",
    b"ul",
    b"wbr",
    b"xmp",
];

/// The SVG elements that hold HTML content.
const SVG_INTEGRATION: &[&[u8]] = &[b"foreignobject", b"desc", b"title"];

/// The `MathML` elements that hold HTML content.
const MATH_INTEGRATION: &[&[u8]] = &[b"mi", b"mo", b"mn", b"ms", b"mtext"];

/// The start tags that close an open `<p>` before they open, as the HTML standard's list of
/// them does.
const CLOSES_P: &[&[u8]] = &[
    b"address",
    b"article",
    b"aside",
    b"blockquote",
    b"button",
    b"center",
    b"dd",
    b"details",
    b"dialog",
    b"dir",
    b"div",
    b"dl",
    b"dt",
    b"fieldset",
    b"figcaption",
    b"figure",
    b"footer",
    b"form",
    b"h1",
    b"h2",
    b"h3",
    b"h4",
    b"h5",
    b"h6",
    b"header",
    b"hgroup",
    b"hr",
    b"image",
    b"input",
    b"li",
    b"listing",
    b"main",
    b"menu",
    b"nav",
    b"ol",
    b"p",
    b"plaintext",
    b"pre",
    b"section",
    b"select",
    b"summary",
    b"table",
    b"textarea",
    b"ul",
    b"xmp",
    b"iframe",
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
        open: Vec::new(),
        overflow: false,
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
    /// The `encoding` of an `annotation-xml`, which decides whether it holds HTML.
    encoding: Option<String>,
    /// The tag has a `color`, `face` or `size` attribute, which a `font` in foreign
    /// content leaves the foreign content with.
    font_attrs: bool,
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

/// The most open elements the scan tracks at once.
const FOREIGN_STACK_MAX: usize = 1024;

/// The namespace of an open element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Namespace {
    Html,
    Svg,
    Math,
}

/// What an open element is to the rules that read HTML inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Integration {
    /// Not an integration point: its children are read in the namespace it is in.
    None,
    /// An SVG HTML integration point (`foreignObject`, `desc`, `title`): its children
    /// are read as HTML.
    Svg,
    /// A `MathML` text integration point (`mi`, `mo`, `mn`, `ms`, `mtext`): its
    /// children are read as HTML, except `mglyph` and `malignmark`.
    MathText,
    /// A `MathML` `annotation-xml` that holds HTML, by its `encoding` attribute.
    AnnotationHtml,
    /// A `MathML` `annotation-xml` that does not: only an `svg` start tag is read as
    /// HTML.
    Annotation,
}

/// An open element, for the rules that depend on what the current node is.
#[derive(Debug, Clone, Copy)]
struct OpenElement<'a> {
    name: &'a [u8],
    namespace: Namespace,
    /// What the element is to the rules that read HTML inside it.
    integration: Integration,
}

/// The scope a search for an open element runs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The default scope, which `SCOPE_MARKERS` ends.
    Default,
    /// The list item scope, which the default scope and `ol` and `ul` end.
    ListItem,
    /// The button scope, which the default scope and `button` end.
    Button,
    /// The table scope, which `html`, `table` and `template` end.
    Table,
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
    /// The open elements, with the namespace the parser gives each. The end tag rules and the
    /// implied end tags both depend on what is open, so the scan keeps the parser's own stack.
    open: Vec<OpenElement<'a>>,
    /// The stack is full, so the scan can no longer follow the parser.
    overflow: bool,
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

    /// The current node: the element the parser is inside.
    fn current(&self) -> Option<OpenElement<'a>> {
        self.open.last().copied()
    }

    /// True when the tokenizer would read `<![CDATA[` as a CDATA section: the current node is
    /// a foreign element, which includes an integration point that has no HTML child open. In
    /// HTML it is a bogus comment that ends at the first `>`.
    fn cdata_allowed(&self) -> bool {
        !self.overflow
            && self
                .current()
                .is_some_and(|top| top.namespace != Namespace::Html)
    }

    /// Pops the foreign elements the parser pops when an HTML tag breaks out of foreign
    /// content: everything down to the current node that is not an HTML element or an
    /// integration point.
    fn leave_foreign_content(&mut self) {
        while let Some(top) = self.current() {
            if top.namespace == Namespace::Html
                || matches!(top.integration, Integration::Svg | Integration::MathText)
            {
                break;
            }
            self.open.pop();
        }
    }

    /// Closes the open elements a start tag closes on its own, as the parser closes them.
    fn close_implied(&mut self, name: &[u8]) {
        // A block element closes an open `p`, which cannot hold it.
        if is_any(name, CLOSES_P) && self.in_scope(Scope::Button, b"p") {
            self.close_p();
        }
        if name.eq_ignore_ascii_case(b"li") {
            self.close_in_scope(Scope::ListItem, name);
        } else if is_any(name, &[b"dd", b"dt"]) {
            self.close_in_scope(Scope::Default, name);
        } else if is_any(name, HEADINGS) {
            // A heading closes an open heading.
            if let Some(top) = self.current()
                && top.namespace == Namespace::Html
                && is_any(top.name, HEADINGS)
            {
                self.open.pop();
            }
        } else if name.eq_ignore_ascii_case(b"option") {
            // An option closes an open option.
            self.close_current(&[b"option"]);
        } else if name.eq_ignore_ascii_case(b"optgroup") {
            // An optgroup closes an open option and an open optgroup.
            self.close_current(&[b"option", b"optgroup"]);
        } else if is_any(name, &[b"td", b"th"]) {
            // A cell closes the cell before it.
            self.close_current(&[b"td", b"th"]);
        } else if name.eq_ignore_ascii_case(b"tr") {
            // A row closes the cell and the row before it.
            self.close_current(&[b"td", b"th", b"tr"]);
        } else if is_any(name, &[b"thead", b"tbody", b"tfoot"]) {
            // A section closes the cells, the row and the section before it.
            self.close_current(&[b"td", b"th", b"tr", b"thead", b"tbody", b"tfoot"]);
        } else if name.eq_ignore_ascii_case(b"table") {
            if self.in_scope(Scope::Table, b"table") {
                self.pop_until_named(b"table");
            }
        } else if name.eq_ignore_ascii_case(b"select") {
            if self.in_scope(Scope::Default, b"select") {
                self.pop_until_named(b"select");
            }
        } else if name.eq_ignore_ascii_case(b"button") {
            if self.in_scope(Scope::Default, b"button") {
                self.generate_implied_end();
                self.pop_until_named(b"button");
            }
        } else if name.eq_ignore_ascii_case(b"nobr") {
            self.close_formatting(b"nobr");
        } else if name.eq_ignore_ascii_case(b"form") {
            if self.in_scope(Scope::Default, b"form") {
                self.generate_implied_end();
                self.pop_until_named(b"form");
            }
        } else if is_any(name, &[b"rt", b"rp"]) {
            if self.in_scope_any(Scope::Default, &[b"rt", b"rp"]) {
                self.generate_implied_end();
                self.pop_until_any(&[b"rt", b"rp"]);
            }
        } else if name.eq_ignore_ascii_case(b"a") {
            self.close_formatting(b"a");
        }
    }

    /// Closes the open elements of those names the parser closes with the current one.
    fn close_current(&mut self, names: &[&[u8]]) {
        while let Some(top) = self.current() {
            if top.namespace == Namespace::Html && is_any(top.name, names) {
                self.open.pop();
            } else {
                return;
            }
        }
    }

    /// True when an open element of that name is in scope.
    fn in_scope(&self, scope: Scope, name: &[u8]) -> bool {
        self.in_scope_any(scope, &[name])
    }

    /// True when an open element of one of those names is in scope.
    fn in_scope_any(&self, scope: Scope, names: &[&[u8]]) -> bool {
        for element in self.open.iter().rev() {
            if element.namespace == Namespace::Html && is_any(element.name, names) {
                return true;
            }
            if Self::ends_scope(scope, element) {
                return false;
            }
        }
        false
    }

    /// True when an open element ends the scope a search runs in.
    fn ends_scope(scope: Scope, element: &OpenElement<'a>) -> bool {
        if element.namespace != Namespace::Html {
            // A foreign integration point ends the scope, as the standard's lists say.
            return matches!(
                element.integration,
                Integration::Svg | Integration::MathText
            );
        }
        match scope {
            Scope::Default => is_any(element.name, SCOPE_MARKERS),
            Scope::ListItem => {
                is_any(element.name, SCOPE_MARKERS) || is_any(element.name, LIST_SCOPE_MARKERS)
            }
            Scope::Button => {
                is_any(element.name, SCOPE_MARKERS) || is_any(element.name, BUTTON_SCOPE_MARKERS)
            }
            Scope::Table => is_any(element.name, TABLE_SCOPE_MARKERS),
        }
    }

    /// Closes the elements the parser closes on its own, as it does before a block end tag.
    fn generate_implied_end(&mut self) {
        while let Some(top) = self.current() {
            if top.namespace != Namespace::Html || !is_any(top.name, CURSORY_IMPLIED_END) {
                return;
            }
            self.open.pop();
        }
    }

    /// Closes the elements the parser closes on its own, except the one named.
    fn generate_implied_end_except(&mut self, except: &[u8]) {
        while let Some(top) = self.current() {
            if top.namespace != Namespace::Html
                || top.name.eq_ignore_ascii_case(except)
                || !is_any(top.name, CURSORY_IMPLIED_END)
            {
                return;
            }
            self.open.pop();
        }
    }

    /// Closes the elements up to and including the open element of that name.
    fn pop_until_named(&mut self, name: &[u8]) {
        self.pop_until_any(&[name]);
    }

    /// Closes the elements up to and including the first open element of one of those names.
    fn pop_until_any(&mut self, names: &[&[u8]]) {
        while let Some(top) = self.current() {
            self.open.pop();
            if top.namespace == Namespace::Html && is_any(top.name, names) {
                break;
            }
        }
    }

    /// Adds the cascade work of one more sheet to the report.
    fn add_work(&mut self, work: &SelectorWork) {
        let total = std::mem::take(&mut self.report.selector_work);
        self.report.selector_work = total.plus(work);
    }

    /// Records the open element a start tag makes, with the namespace the parser gives it.
    ///
    /// An element in HTML content is an HTML element, except for `svg` and `math`, which
    /// start foreign content. An element in foreign content takes the namespace of the
    /// current node, and the integration points among them hold HTML.
    fn push_element(&mut self, name: &'a [u8], encoding: Option<&str>) {
        if self.open.len() >= FOREIGN_STACK_MAX {
            // The scan lost track of the parser, so it reads the rest as foreign content,
            // which is the safe direction: the scan sees the markup the parser may build.
            self.overflow = true;
            return;
        }
        let element = if self.html_rules(name) {
            let namespace = if name.eq_ignore_ascii_case(b"svg") {
                Namespace::Svg
            } else if name.eq_ignore_ascii_case(b"math") {
                Namespace::Math
            } else {
                Namespace::Html
            };
            OpenElement {
                name,
                namespace,
                integration: Integration::None,
            }
        } else {
            let namespace = self.current().map_or(Namespace::Html, |top| top.namespace);
            let integration = match namespace {
                Namespace::Svg if is_any(name, SVG_INTEGRATION) => Integration::Svg,
                Namespace::Math if is_any(name, MATH_INTEGRATION) => Integration::MathText,
                Namespace::Math if name.eq_ignore_ascii_case(b"annotation-xml") => match encoding {
                    Some("text/html" | "application/xhtml+xml") => Integration::AnnotationHtml,
                    _ => Integration::Annotation,
                },
                _ => Integration::None,
            };
            OpenElement {
                name,
                namespace,
                integration,
            }
        };
        self.open.push(element);
    }

    /// True when the parser reads a start tag with this name as HTML, and not with the
    /// foreign-content rules.
    ///
    /// The foreign rules apply unless the current node is an HTML element or an integration
    /// point, where the parser reads HTML. A `MathML` text integration point keeps
    /// `mglyph` and `malignmark` in `MathML`, and an `annotation-xml` reads an `svg` start
    /// tag as HTML.
    fn html_rules(&self, name: &[u8]) -> bool {
        if self.overflow {
            return false;
        }
        let Some(top) = self.current() else {
            return true;
        };
        match top.namespace {
            Namespace::Html => true,
            _ => match top.integration {
                Integration::Svg | Integration::AnnotationHtml => true,
                Integration::MathText => !is_any(name, &[b"mglyph", b"malignmark"]),
                Integration::Annotation => name.eq_ignore_ascii_case(b"svg"),
                Integration::None => false,
            },
        }
    }

    /// True when a start tag leaves the foreign content, as the breakout list says.
    fn breaks_out(name: &[u8], font_attrs: bool) -> bool {
        if name.eq_ignore_ascii_case(b"font") {
            // A `font` only leaves the foreign content with a `color`, `face` or
            // `size` attribute.
            return font_attrs;
        }
        is_any(name, BREAKOUT)
    }

    /// An end tag closes the elements the parser closes with it.
    ///
    /// In HTML content it closes the nearest open element of its name. In foreign content it
    /// walks down the stack, closing the nearest open element of its name, and stops at the
    /// first HTML element, which the parser then closes with the HTML rules.
    fn close_element(&mut self, name: &'a [u8]) {
        if self
            .current()
            .is_some_and(|top| top.namespace != Namespace::Html)
        {
            // `</p>` and `</br>` leave the foreign content, as the standard says.
            if is_any(name, &[b"p", b"br"]) {
                self.leave_foreign_content();
            } else {
                self.close_foreign(name);
                return;
            }
        }
        self.close_in_html(name);
    }

    /// An end tag in foreign content closes the nearest open element of its name, walking
    /// down the stack, and stops at the first HTML element, which the parser hands back to
    /// the HTML rules.
    fn close_foreign(&mut self, name: &'a [u8]) {
        let mut first = true;
        let mut at = self.open.len();
        while at > 0 {
            at -= 1;
            let Some(element) = self.open.get(at).copied() else {
                return;
            };
            if !first && element.namespace == Namespace::Html {
                self.close_in_html(name);
                return;
            }
            if element.name.eq_ignore_ascii_case(name) {
                // The element and everything above it are closed.
                self.open.truncate(at);
                return;
            }
            first = false;
        }
        // Nothing matched: the parser ignores the tag.
    }

    /// An end tag in HTML content closes the element the parser closes with it.
    fn close_in_html(&mut self, name: &'a [u8]) {
        if name.eq_ignore_ascii_case(b"p") {
            self.close_p();
        } else if name.eq_ignore_ascii_case(b"li") {
            self.close_in_scope(Scope::ListItem, name);
        } else if is_any(name, &[b"dd", b"dt"]) {
            self.close_in_scope(Scope::Default, name);
        } else if is_any(name, HEADINGS) {
            self.close_heading();
        } else if is_any(name, BLOCK_END) {
            self.close_block(name);
        } else if is_any(name, FORMATTING_END) {
            self.close_formatting(name);
        } else if name.eq_ignore_ascii_case(b"form") {
            self.close_block(name);
        } else if is_any(name, &[b"body", b"html", b"br"]) {
            // The parser only changes its insertion mode, and leaves the elements open.
        } else {
            self.close_any_other_end_tag(name);
        }
    }

    /// Closes a `p` element, as the `</p>` end tag and the block start tags do.
    fn close_p(&mut self) {
        self.generate_implied_end_except(b"p");
        // The parser pops the elements up to and including the `p`.
        while let Some(top) = self.current() {
            self.open.pop();
            if top.namespace == Namespace::Html && top.name.eq_ignore_ascii_case(b"p") {
                break;
            }
        }
    }

    /// Closes the open element an end tag names, when it is in scope.
    fn close_in_scope(&mut self, scope: Scope, name: &[u8]) {
        if !self.in_scope(scope, name) {
            return;
        }
        self.generate_implied_end_except(name);
        self.pop_until_named(name);
    }

    /// Closes a block element an end tag names, when it is in scope.
    fn close_block(&mut self, name: &[u8]) {
        if !self.in_scope(Scope::Default, name) {
            return;
        }
        self.generate_implied_end();
        self.pop_until_named(name);
    }

    /// Closes a heading: the parser pops the elements up to and including the heading.
    fn close_heading(&mut self) {
        if !self.in_scope_any(Scope::Default, HEADINGS) {
            return;
        }
        self.generate_implied_end();
        self.pop_until_any(HEADINGS);
    }

    /// The generic end tag closes the nearest open element of its name. A special element in
    /// the way stops the search, and the parser ignores the tag then.
    fn close_any_other_end_tag(&mut self, name: &[u8]) {
        let mut found = None;
        for (at, element) in self.open.iter().enumerate().rev() {
            if element.namespace == Namespace::Html && element.name.eq_ignore_ascii_case(name) {
                found = Some(at);
                break;
            }
            if element.namespace == Namespace::Html && is_any(element.name, SPECIAL) {
                return;
            }
        }
        let Some(at) = found else {
            return;
        };
        self.generate_implied_end_except(name);
        self.open.truncate(at);
    }

    /// The adoption agency closes the formatting element an end tag names.
    ///
    /// Without a special element below it the parser closes everything down to and including
    /// the formatting element. With one, the formatting element is closed where it stands and
    /// a copy of it takes the place of the special element.
    fn close_formatting(&mut self, name: &'a [u8]) {
        let Some(target) = self.open.iter().rposition(|element| {
            element.namespace == Namespace::Html && element.name.eq_ignore_ascii_case(name)
        }) else {
            // No formatting element is open: the generic rule applies.
            self.close_any_other_end_tag(name);
            return;
        };
        // The furthest block is the first special element at or above the formatting one.
        let block = self.open.get(target..).and_then(|rest| {
            rest.iter()
                .position(|element| {
                    element.namespace == Namespace::Html && is_any(element.name, SPECIAL)
                })
                .map(|offset| target + offset)
        });
        match block {
            None => self.open.truncate(target),
            Some(block) => {
                self.open.remove(target);
                let at = block.min(self.open.len());
                self.open.insert(
                    at,
                    OpenElement {
                        name,
                        namespace: Namespace::Html,
                        integration: Integration::None,
                    },
                );
            }
        }
    }

    fn end_tag(&mut self) {
        self.at += 2;
        let name = self.name();
        self.close_element(name);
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
        let TagAttributes {
            slash,
            srcdoc,
            colspan,
            rowspan,
            encoding,
            font_attrs,
        } = self.attributes(name)?;
        self.count_table_columns(name, colspan, rowspan)?;
        // Whether the tag is read with the HTML rules or with the foreign-content rules,
        // which is decided by what is open before it.
        let mut html = self.html_rules(name);
        if !html && Self::breaks_out(name, font_attrs) {
            // The tag leaves the foreign content, and the parser reads it as HTML.
            self.leave_foreign_content();
            html = true;
        }
        if html {
            // The elements the tag closes on its own, as the parser closes them.
            self.close_implied(name);
        }
        self.count_node()?;
        // An element sits between the text around it, so the text after it is a node of its own.
        self.text_pending = false;
        let is_root_of_foreign = is_any(name, &[b"svg", b"math"]);
        // The HTML parser ignores a trailing slash on an element that is not void, so
        // `<div/>` is an open div. Only inside foreign content does it close the element.
        let closed_by_slash = slash && (!html || is_root_of_foreign);
        let void = is_any(name, VOID);
        // A `<style>` in foreign content takes the text of all its children as its
        // stylesheet, so markup inside it splits the CSS where this scan cannot follow. Such
        // an element is renamed, and what it holds stops being CSS.
        let renamed = !html
            && !closed_by_slash
            && name.eq_ignore_ascii_case(b"style")
            && self.style_holds_markup();
        if renamed {
            self.report
                .edits
                .push(Edit::fixed(name_start, name_end, RENAMED_STYLE));
            name = RENAMED_STYLE.as_bytes();
        }
        if !(void || closed_by_slash) {
            self.push_element(name, encoding.as_deref());
        }
        if !(void || closed_by_slash || is_any(name, DEPTH_NEUTRAL)) {
            self.depth = self.depth.saturating_add(1);
            self.limits.check(LimitKind::DomDepth, widen(self.depth))?;
        }
        if let Some((doc, name_at)) = srcdoc
            && self.nesting < MAX_SRCDOC_DEPTH
        {
            let nested = scan_document(&doc, self.limits, self.base, self.nodes, self.nesting + 1)?;
            self.add_work(&nested.selector_work);
            if !nested.edits.is_empty() {
                // Edits inside an entity-encoded value cannot be mapped back, so the nested
                // document is dropped whole.
                self.refuse_attribute(name_at, nested.refused.into_iter().next());
            }
        }
        if !closed_by_slash && is_any(name, RAW_TEXT) {
            if html {
                self.raw_text(name)?;
            } else {
                // Inside `svg` and `math` the HTML parser does not switch to raw text: tags
                // in a `<style>` are tags. Skipping the content as text would hide a
                // `<link>` or `<img>` from this scan, so it is tokenised as markup, and a
                // `<style>` also has its content measured as CSS.
                if !renamed && name.eq_ignore_ascii_case(b"style") {
                    self.measure_style_ahead(name)?;
                }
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

    /// Refuses a URL that Blitz cannot resolve against the base, because it panics on it.
    fn refuse_unresolvable_url(
        &mut self,
        value: Option<&AttributeValue<'_>>,
        name_at: (usize, usize),
    ) {
        let Some(raw) = value else {
            return;
        };
        let decoded = decode_entities(raw.text);
        if !url_resolves(&decoded, self.base) {
            let error = LoadError::Unresolvable {
                url: shorten(&decoded),
            };
            self.refuse_attribute(name_at, Some(error));
        }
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
        let mut encoding: Option<String> = None;
        let mut font_attrs = false;
        while let Some(c) = self.peek(0) {
            match c {
                b'>' => {
                    self.at += 1;
                    return Ok(TagAttributes {
                        slash,
                        srcdoc,
                        colspan,
                        rowspan,
                        encoding,
                        font_attrs,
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
                    if attr_name.eq_ignore_ascii_case(b"encoding")
                        && let Some(raw) = value.as_ref()
                    {
                        encoding = Some(decode_entities(raw.text));
                    }
                    if is_any(attr_name, &[b"color", b"face", b"size"]) {
                        // A `font` with one of these leaves the foreign content.
                        font_attrs = true;
                    }
                    if is_iframe && attr_name.eq_ignore_ascii_case(b"srcdoc") {
                        srcdoc = value.map(|v| (decode_entities(v.text), v.value_at));
                    } else if is_any(attr_name, URL_ATTRIBUTES) {
                        self.refuse_unresolvable_url(value.as_ref(), name_at);
                    }
                }
            }
        }
        Ok(TagAttributes {
            slash,
            srcdoc,
            colspan,
            rowspan,
            encoding,
            font_attrs,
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
            self.add_work(&sheet.selector_work);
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
