//! A cheap pass over HTML source that runs before the real parser, so a hostile document is
//! turned away before Blitz allocates a tree for it.
//!
//! The scan is a tag tokenizer, not an HTML parser. It counts start tags, text runs and
//! comments as nodes, tracks element nesting, counts attributes per tag, and runs the CSS scan
//! over `<style>` content. It stops at the first limit it sees cross.
//!
//! It must never reject a document the parser would accept within the same limits, so where
//! the real tree is smaller than the tag stream it errs on the side of counting less:
//!
//! - elements with optional end tags (`p`, `li`, `td` and friends) and `html`, `head`, `body`
//!   do not deepen the nesting, because the parser closes them implicitly;
//! - the nesting starts at 2, for the `html` and `body` the parser always supplies.
//!
//! The tree check after parsing (`dom_check`) is exact and has the last word; this pass exists
//! to bound the memory a document can make the parser use before that check runs. It also
//! reads `<iframe srcdoc>` values as nested documents, because Blitz parses them into
//! sub-documents the tree check does not enter.

use super::css_scan::scan_css;
use super::limits::{Exceeded, LimitKind, Limits, widen};

/// Blitz stops loading nested documents at this depth, so the scan does not need to go deeper.
const MAX_SRCDOC_DEPTH: usize = 10;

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

/// Measures `html` against the document limits. `Ok` means the scan found no crossing, not
/// that the document is valid.
pub(super) fn scan_html(html: &str, limits: &Limits) -> Result<(), Exceeded> {
    let mut nodes = 0;
    scan_document(html, limits, &mut nodes, 0)
}

fn scan_document(
    html: &str,
    limits: &Limits,
    nodes: &mut usize,
    nesting: usize,
) -> Result<(), Exceeded> {
    Tokenizer {
        bytes: html.as_bytes(),
        at: 0,
        limits,
        nodes,
        depth: 2,
        nesting,
    }
    .run()
}

struct Tokenizer<'a> {
    bytes: &'a [u8],
    at: usize,
    limits: &'a Limits,
    /// Shared with nested `srcdoc` documents, so one document cannot hide its size in them.
    nodes: &'a mut usize,
    depth: usize,
    /// How many `srcdoc` levels deep this tokenizer is.
    nesting: usize,
}

impl<'a> Tokenizer<'a> {
    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at.saturating_add(ahead)).copied()
    }

    fn count_node(&mut self) -> Result<(), Exceeded> {
        *self.nodes = self.nodes.saturating_add(1);
        self.limits.check(LimitKind::NodeCount, widen(*self.nodes))
    }

    fn run(mut self) -> Result<(), Exceeded> {
        while self.at < self.bytes.len() {
            if self.peek(0) == Some(b'<') {
                self.markup()?;
            } else {
                self.text()?;
            }
        }
        Ok(())
    }

    /// A text run counts as one node when it holds anything but whitespace.
    fn text(&mut self) -> Result<(), Exceeded> {
        let mut visible = false;
        while let Some(c) = self.peek(0) {
            if c == b'<' {
                break;
            }
            visible |= !c.is_ascii_whitespace();
            self.at += 1;
        }
        if visible { self.count_node() } else { Ok(()) }
    }

    fn markup(&mut self) -> Result<(), Exceeded> {
        match self.peek(1) {
            Some(b'!') if self.starts_with_at(2, b"--") => {
                self.at += 4;
                self.skip_past(b"-->");
                self.count_node()
            }
            Some(b'!' | b'?') => {
                self.skip_past(b">");
                self.count_node()
            }
            Some(b'/') if self.peek(2).is_some_and(|c| c.is_ascii_alphabetic()) => {
                self.end_tag();
                Ok(())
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

    fn end_tag(&mut self) {
        self.at += 2;
        let neutral = is_any(self.name(), DEPTH_NEUTRAL);
        if !neutral {
            self.depth = self.depth.saturating_sub(1).max(2);
        }
        self.skip_past(b">");
    }

    fn start_tag(&mut self) -> Result<(), Exceeded> {
        self.at += 1;
        let name = self.name();
        self.count_node()?;
        let (self_closing, srcdoc) = self.attributes(is_any(name, &[b"iframe"]))?;
        let void = is_any(name, VOID);
        if !(void || self_closing || is_any(name, DEPTH_NEUTRAL)) {
            self.depth = self.depth.saturating_add(1);
            self.limits.check(LimitKind::DomDepth, widen(self.depth))?;
        }
        if let Some(doc) = srcdoc
            && self.nesting < MAX_SRCDOC_DEPTH
        {
            scan_document(&doc, self.limits, self.nodes, self.nesting + 1)?;
        }
        if !self_closing && is_any(name, RAW_TEXT) {
            self.raw_text(name)?;
        }
        Ok(())
    }

    /// Reads attributes up to the `>` that closes the tag. Returns whether the tag was
    /// self-closed and, for an iframe, the decoded `srcdoc` value.
    fn attributes(&mut self, is_iframe: bool) -> Result<(bool, Option<String>), Exceeded> {
        let mut count = 0_usize;
        let mut srcdoc = None;
        let mut self_closing = false;
        while let Some(c) = self.peek(0) {
            match c {
                b'>' => {
                    self.at += 1;
                    return Ok((self_closing, srcdoc));
                }
                b'/' => {
                    self_closing = self.peek(1) == Some(b'>');
                    self.at += 1;
                }
                c if c.is_ascii_whitespace() => self.at += 1,
                _ => {
                    self_closing = false;
                    count += 1;
                    self.limits.check(LimitKind::AttributeCount, widen(count))?;
                    let attr_name = self.name();
                    let is_srcdoc = is_iframe && attr_name.eq_ignore_ascii_case(b"srcdoc");
                    let value = self.attribute_value();
                    if is_srcdoc {
                        srcdoc = value.map(decode_entities);
                    }
                }
            }
        }
        Ok((self_closing, srcdoc))
    }

    /// Reads `= value` if present. The value is returned only as text, never interpreted.
    fn attribute_value(&mut self) -> Option<&'a str> {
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
        self.bytes
            .get(start..end)
            .and_then(|b| std::str::from_utf8(b).ok())
    }

    /// Skips element content that is text, measuring it as CSS when it is a stylesheet.
    fn raw_text(&mut self, name: &[u8]) -> Result<(), Exceeded> {
        let start = self.at;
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
        if name.eq_ignore_ascii_case(b"style")
            && let Some(css) = self.bytes.get(start..self.at)
        {
            scan_css(&String::from_utf8_lossy(css), self.limits)?;
        }
        Ok(())
    }
}

/// Decodes the character references that can hide markup in an attribute value. Anything
/// else is left as written, which only under-counts.
fn decode_entities(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        out.push_str(rest.get(..amp).unwrap_or_default());
        let tail = rest.get(amp + 1..).unwrap_or_default();
        let decoded = tail.find(';').filter(|end| *end <= 8).and_then(|end| {
            let name = tail.get(..end)?;
            let ch = match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((ch, end + 1))
        });
        if let Some((ch, used)) = decoded {
            out.push(ch);
            rest = tail.get(used..).unwrap_or_default();
        } else {
            out.push('&');
            rest = tail;
        }
    }
    out.push_str(rest);
    out
}
