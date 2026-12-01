//! Load a document: parse the HTML, then add each author stylesheet in order.

use crate::domain::ids::NodeId;

/// Turns HTML text into a document. The adapter parses the base URL and the markup.
pub trait DocumentParser {
    /// The parsed document.
    type Document: StylesheetSink<Error = Self::Error>;
    /// The adapter's typed failure.
    type Error;

    /// Parses `html`; relative URLs resolve against `base_url` when given.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a bad base URL or oversized input.
    fn parse(&self, html: &str, base_url: Option<&str>) -> Result<Self::Document, Self::Error>;
}

/// Accepts author stylesheets.
pub trait StylesheetSink {
    /// The adapter's typed failure.
    type Error;

    /// Adds a stylesheet after the ones already present.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for an oversized stylesheet.
    fn add_stylesheet(&mut self, css: &str) -> Result<(), Self::Error>;
}

/// What to load.
#[derive(Debug, Clone, Copy)]
pub struct DocumentSource<'a> {
    /// The HTML text.
    pub html: &'a str,
    /// The absolute URL of the document, for relative references.
    pub base_url: Option<&'a str>,
    /// Author stylesheets added after the document's own, in order.
    pub stylesheets: &'a [&'a str],
}

/// Parses the source and adds its stylesheets.
///
/// # Errors
///
/// Returns the first error from the parser or from adding a stylesheet.
///
/// ```
/// use ohmy::application::load_document::{
///     DocumentParser, DocumentSource, StylesheetSink, load_document,
/// };
///
/// struct Doc(Vec<String>);
/// impl StylesheetSink for Doc {
///     type Error = ();
///     fn add_stylesheet(&mut self, css: &str) -> Result<(), ()> {
///         self.0.push(css.to_owned());
///         Ok(())
///     }
/// }
/// struct Parser;
/// impl DocumentParser for Parser {
///     type Document = Doc;
///     type Error = ();
///     fn parse(&self, _html: &str, _base: Option<&str>) -> Result<Doc, ()> {
///         Ok(Doc(Vec::new()))
///     }
/// }
///
/// let source = DocumentSource { html: "<p>", base_url: None, stylesheets: &["p{}"] };
/// let doc = load_document(&Parser, &source);
/// assert_eq!(doc.map(|d| d.0), Ok(vec!["p{}".to_owned()]));
/// ```
pub fn load_document<P: DocumentParser>(
    parser: &P,
    source: &DocumentSource<'_>,
) -> Result<P::Document, P::Error> {
    let mut document = parser.parse(source.html, source.base_url)?;
    for css in source.stylesheets {
        document.add_stylesheet(css)?;
    }
    Ok(document)
}

/// The node a document's root element has, for callers that start from the top.
pub trait RootLookup {
    /// The root element, if the document has one.
    fn root(&self) -> Option<NodeId>;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Doc(Vec<String>);
    impl StylesheetSink for Doc {
        type Error = String;
        fn add_stylesheet(&mut self, css: &str) -> Result<(), String> {
            if css == "bad" {
                return Err("bad sheet".to_owned());
            }
            self.0.push(css.to_owned());
            Ok(())
        }
    }
    impl RootLookup for Doc {
        fn root(&self) -> Option<NodeId> {
            Some(NodeId(1))
        }
    }
    struct Parser;
    impl DocumentParser for Parser {
        type Document = Doc;
        type Error = String;
        fn parse(&self, html: &str, _base: Option<&str>) -> Result<Doc, String> {
            if html.is_empty() {
                Err("empty".to_owned())
            } else {
                Ok(Doc(Vec::new()))
            }
        }
    }

    fn source<'a>(html: &'a str, sheets: &'a [&'a str]) -> DocumentSource<'a> {
        DocumentSource {
            html,
            base_url: None,
            stylesheets: sheets,
        }
    }

    #[test]
    fn adds_stylesheets_in_order() {
        let doc = load_document(&Parser, &source("<p>", &["a{}", "b{}"]));
        assert_eq!(
            doc.as_ref().map(|d| d.0.clone()),
            Ok(vec!["a{}".into(), "b{}".into()])
        );
        assert_eq!(doc.ok().and_then(|d| d.root()), Some(NodeId(1)));
    }

    #[test]
    fn stops_at_the_first_failure() {
        assert_eq!(
            load_document(&Parser, &source("", &[])).err(),
            Some("empty".to_owned())
        );
        assert_eq!(
            load_document(&Parser, &source("<p>", &["a{}", "bad", "c{}"])).err(),
            Some("bad sheet".to_owned())
        );
    }
}
