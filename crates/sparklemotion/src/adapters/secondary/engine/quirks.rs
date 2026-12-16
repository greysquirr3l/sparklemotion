//! The rendering mode a document's doctype puts it in.
//!
//! A document with no doctype, or with one from before HTML 4, is a quirks-mode document:
//! browsers lay it out by the rules of the quirks-mode standard
//! (<https://quirks.spec.whatwg.org/>) rather than by the CSS rules alone. Sparklemotion reads
//! the mode off the doctype the way the HTML parser does, so a page without a doctype is laid
//! out the way Chrome lays it out.
//!
//! Only a doctype that comes before any content counts: a doctype after the first element is a
//! parse error the parser ignores, and such a document has no doctype at all. The token is read
//! with html5ever's tokenizer, the tokenizer the parse itself uses, and the decision is made
//! with the table the HTML standard gives
//! (<https://html.spec.whatwg.org/multipage/syntax.html#the-doctype>). The parser's own decision
//! comes from the same table, and a test below checks the two against each other.

use std::cell::{Cell, RefCell};

use html5ever::buffer_queue::BufferQueue;
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{Doctype, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};

/// The rendering mode a document's doctype puts it in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuirksMode {
    /// The document is laid out by the CSS rules alone.
    #[default]
    NoQuirks,
    /// The document is laid out by the CSS rules, except for the quirks that a quirks-mode
    /// document has too.
    LimitedQuirks,
    /// The document is laid out by the quirks-mode rules.
    Quirks,
}

/// How much of the source is tokenized at a time. A doctype is at the front of a document, so
/// the tokenizer is normally stopped after the first piece.
const CHUNK: usize = 4_096;

/// The public identifiers that put a document in quirks mode, matched in full.
const QUIRKY_PUBLIC_IDS: &[&str] = &[
    "-//w3o//dtd w3 html strict 3.0//en//",
    "-/w3c/dtd html 4.0 transitional/en",
    "html",
];

/// The system identifiers that put a document in quirks mode, matched in full.
const QUIRKY_SYSTEM_IDS: &[&str] = &["http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd"];

/// The public identifier prefixes that put a document in quirks mode. These are the doctypes
/// from before HTML 4, which browsers kept laying out the old way for years.
const QUIRKY_PUBLIC_PREFIXES: &[&str] = &[
    "-//advasoft ltd//dtd html 3.0 aswedit + extensions//",
    "-//as//dtd html 3.0 aswedit + extensions//",
    "-//ietf//dtd html 2.0 level 1//",
    "-//ietf//dtd html 2.0 level 2//",
    "-//ietf//dtd html 2.0 strict level 1//",
    "-//ietf//dtd html 2.0 strict level 2//",
    "-//ietf//dtd html 2.0 strict//",
    "-//ietf//dtd html 2.0//",
    "-//ietf//dtd html 2.1e//",
    "-//ietf//dtd html 3.0//",
    "-//ietf//dtd html 3.2 final//",
    "-//ietf//dtd html 3.2//",
    "-//ietf//dtd html 3//",
    "-//ietf//dtd html level 0//",
    "-//ietf//dtd html level 1//",
    "-//ietf//dtd html level 2//",
    "-//ietf//dtd html level 3//",
    "-//ietf//dtd html strict level 0//",
    "-//ietf//dtd html strict level 1//",
    "-//ietf//dtd html strict level 2//",
    "-//ietf//dtd html strict level 3//",
    "-//ietf//dtd html strict//",
    "-//ietf//dtd html//",
    "-//metrius//dtd metrius presentational//",
    "-//microsoft//dtd internet explorer 2.0 html strict//",
    "-//microsoft//dtd internet explorer 2.0 html//",
    "-//microsoft//dtd internet explorer 2.0 tables//",
    "-//microsoft//dtd internet explorer 3.0 html strict//",
    "-//microsoft//dtd internet explorer 3.0 html//",
    "-//microsoft//dtd internet explorer 3.0 tables//",
    "-//netscape comm. corp.//dtd html//",
    "-//netscape comm. corp.//dtd strict html//",
    "-//o'reilly and associates//dtd html 2.0//",
    "-//o'reilly and associates//dtd html extended 1.0//",
    "-//o'reilly and associates//dtd html extended relaxed 1.0//",
    "-//softquad software//dtd hotmetal pro 6.0::19990601::extensions to html 4.0//",
    "-//softquad//dtd hotmetal pro 4.0::19971010::extensions to html 4.0//",
    "-//spyglass//dtd html 2.0 extended//",
    "-//sq//dtd html 2.0 hotmetal + extensions//",
    "-//sun microsystems corp.//dtd hotjava html//",
    "-//sun microsystems corp.//dtd hotjava strict html//",
    "-//w3c//dtd html 3 1995-03-24//",
    "-//w3c//dtd html 3.2 draft//",
    "-//w3c//dtd html 3.2 final//",
    "-//w3c//dtd html 3.2//",
    "-//w3c//dtd html 3.2s draft//",
    "-//w3c//dtd html 4.0 frameset//",
    "-//w3c//dtd html 4.0 transitional//",
    "-//w3c//dtd html experimental 19960712//",
    "-//w3c//dtd html experimental 970421//",
    "-//w3c//dtd w3 html//",
    "-//w3o//dtd w3 html 3.0//",
    "-//webtechs//dtd mozilla html 2.0//",
    "-//webtechs//dtd mozilla html//",
];

/// The public identifier prefixes that put a document in limited quirks mode.
const LIMITED_QUIRKY_PUBLIC_PREFIXES: &[&str] = &[
    "-//w3c//dtd xhtml 1.0 frameset//",
    "-//w3c//dtd xhtml 1.0 transitional//",
];

/// The public identifier prefixes of the HTML 4.01 doctypes. They are quirks mode without a
/// system identifier and limited quirks mode with one.
const HTML4_PUBLIC_PREFIXES: &[&str] = &[
    "-//w3c//dtd html 4.01 frameset//",
    "-//w3c//dtd html 4.01 transitional//",
];

/// The mode the doctype of `html` puts the document in.
pub(super) fn detect(html: &str) -> QuirksMode {
    first_doctype(html).map_or(QuirksMode::Quirks, |doctype| mode_for(&doctype))
}

/// The document's doctype, if it has one that the parser would act on.
fn first_doctype(html: &str) -> Option<Doctype> {
    let tokenizer = Tokenizer::new(DoctypeSink::default(), TokenizerOpts::default());
    let queue = BufferQueue::default();
    for piece in pieces(html, CHUNK) {
        queue.push_back(StrTendril::from(piece));
        // The tokenizer's "done" means it has no more input to work on, not that the
        // document has ended, so the pieces keep coming.
        let _ = tokenizer.feed(&queue);
        // The doctype is the first thing a document has, so the tokenizer is stopped as soon as
        // it has found one or as soon as the content starts.
        if tokenizer.sink.doctype.borrow().is_some() || tokenizer.sink.content.get() {
            break;
        }
    }
    tokenizer.sink.doctype.take()
}

/// What the tokenizer found before the document's content started.
#[derive(Default)]
struct DoctypeSink {
    /// The document's doctype, if the tokenizer met one before any content.
    doctype: RefCell<Option<Doctype>>,
    /// Whether the tokenizer met content, which ends the parser's search for a doctype.
    content: Cell<bool>,
}

impl TokenSink for DoctypeSink {
    type Handle = ();

    fn process_token(&self, token: Token, _line_number: u64) -> TokenSinkResult<()> {
        match token {
            Token::DoctypeToken(doctype) => {
                // A doctype after the content is a parse error the parser ignores, so it does
                // not make the document a standards-mode document.
                if !self.content.get() && self.doctype.borrow().is_none() {
                    *self.doctype.borrow_mut() = Some(doctype);
                }
            }
            // A comment and whitespace are skipped by the parser before the doctype, so they
            // leave the search for one open.
            Token::CommentToken(_) => {}
            Token::CharacterTokens(chars) if chars.chars().all(|c| c.is_ascii_whitespace()) => {}
            _ => self.content.set(true),
        }
        TokenSinkResult::Continue
    }
}

/// The text in pieces of at most `size` bytes, cut at character boundaries.
fn pieces(text: &str, size: usize) -> impl Iterator<Item = &str> {
    let mut start = 0;
    std::iter::from_fn(move || {
        let rest = text.get(start..)?;
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(size);
        while end < rest.len() && !rest.is_char_boundary(end) {
            end += 1;
        }
        let piece = rest.get(..end)?;
        start += end;
        Some(piece)
    })
}

/// The mode the doctype puts the document in.
fn mode_for(doctype: &Doctype) -> QuirksMode {
    let name = doctype.name.as_deref();
    let public = doctype.public_id.as_deref().map(str::to_ascii_lowercase);
    let system = doctype.system_id.as_deref().map(str::to_ascii_lowercase);

    if doctype.force_quirks || name != Some("html") {
        return QuirksMode::Quirks;
    }
    if public
        .as_deref()
        .is_some_and(|id| QUIRKY_PUBLIC_IDS.contains(&id))
        || system
            .as_deref()
            .is_some_and(|id| QUIRKY_SYSTEM_IDS.contains(&id))
        || public
            .as_deref()
            .is_some_and(|id| starts_with_any(id, QUIRKY_PUBLIC_PREFIXES))
    {
        return QuirksMode::Quirks;
    }
    if public
        .as_deref()
        .is_some_and(|id| starts_with_any(id, LIMITED_QUIRKY_PUBLIC_PREFIXES))
    {
        return QuirksMode::LimitedQuirks;
    }
    if public
        .as_deref()
        .is_some_and(|id| starts_with_any(id, HTML4_PUBLIC_PREFIXES))
    {
        return if system.is_some() {
            QuirksMode::LimitedQuirks
        } else {
            QuirksMode::Quirks
        };
    }
    QuirksMode::NoQuirks
}

/// Whether `id` starts with any of the prefixes.
fn starts_with_any(id: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| id.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The doctypes the decision is checked against, with the mode each one puts the document
    /// in. The modes are the ones the HTML standard's table gives.
    const CASES: &[(&str, QuirksMode)] = &[
        ("<!DOCTYPE html>", QuirksMode::NoQuirks),
        ("<!doctype HTML>", QuirksMode::NoQuirks),
        (
            "<!DOCTYPE html SYSTEM \"about:legacy-compat\">",
            QuirksMode::NoQuirks,
        ),
        (
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\">",
            QuirksMode::Quirks,
        ),
        (
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01 Transitional//EN\" \
             \"http://www.w3.org/TR/html4/strict.dtd\">",
            QuirksMode::LimitedQuirks,
        ),
        (
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Transitional//EN\">",
            QuirksMode::LimitedQuirks,
        ),
        (
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.0 Frameset//EN\">",
            QuirksMode::LimitedQuirks,
        ),
        (
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.0 Transitional//EN\">",
            QuirksMode::Quirks,
        ),
        ("<!DOCTYPE html PUBLIC \"html\">", QuirksMode::Quirks),
        (
            "<!DOCTYPE html SYSTEM \"http://www.ibm.com/data/dtd/v11/ibmxhtml1-transitional.dtd\">",
            QuirksMode::Quirks,
        ),
        ("<!DOCTYPE svg>", QuirksMode::Quirks),
        ("", QuirksMode::Quirks),
        ("<p>text</p>", QuirksMode::Quirks),
        ("<!-- a comment --><!DOCTYPE html>", QuirksMode::NoQuirks),
        ("\n\t<!DOCTYPE html>", QuirksMode::NoQuirks),
        // A doctype after the content is a parse error the parser ignores.
        ("<p>text</p><!DOCTYPE html>", QuirksMode::Quirks),
    ];

    /// The mode html5ever's own parser decides for a document, which is the mode the document
    /// is laid out by.
    fn html5ever_mode(html: &str) -> QuirksMode {
        use blitz_dom::{BaseDocument, DocumentConfig};
        use blitz_html::DocumentHtmlParser;
        use html5ever::ParseOpts;
        use html5ever::tree_builder::{QuirksMode as ParserMode, TreeBuilderOpts};

        let mut doc = BaseDocument::new(DocumentConfig::default());
        let mut mutator = doc.mutate();
        let sink = DocumentHtmlParser::new(&mut mutator);
        let opts = ParseOpts {
            tokenizer: TokenizerOpts::default(),
            tree_builder: TreeBuilderOpts {
                exact_errors: false,
                scripting_enabled: false,
                iframe_srcdoc: false,
                drop_doctype: true,
                quirks_mode: ParserMode::NoQuirks,
            },
        };
        // The parser is driven by hand rather than through its reader, so the sink stays
        // readable afterwards: the parser's own reader takes the sink and drops it.
        let parser = html5ever::parse_document(sink, opts);
        parser.input_buffer.push_back(StrTendril::from(html));
        let _ = parser.tokenizer.feed(&parser.input_buffer);
        // The end of the document is what puts a document with no doctype in quirks mode.
        parser.tokenizer.end();
        match parser.tokenizer.sink.sink.quirks_mode.get() {
            ParserMode::NoQuirks => QuirksMode::NoQuirks,
            ParserMode::LimitedQuirks => QuirksMode::LimitedQuirks,
            ParserMode::Quirks => QuirksMode::Quirks,
        }
    }

    #[test]
    fn the_doctype_decides_the_mode() {
        for (doctype, expected) in CASES {
            assert_eq!(detect(doctype), *expected, "{doctype}");
        }
    }

    #[test]
    fn the_mode_is_the_one_the_parser_decides() {
        for (doctype, _) in CASES {
            assert_eq!(detect(doctype), html5ever_mode(doctype), "{doctype}");
        }
    }

    #[test]
    fn a_doctype_past_the_first_piece_is_still_found() {
        // The doctype is looked for in pieces, so a document whose first piece holds only
        // whitespace still finds the doctype that follows it.
        let padding = " ".repeat(CHUNK + 16);
        let html = format!("{padding}<!DOCTYPE html><p>text</p>");
        assert_eq!(detect(&html), QuirksMode::NoQuirks);
        assert_eq!(detect(&html), html5ever_mode(&html));
    }
}
