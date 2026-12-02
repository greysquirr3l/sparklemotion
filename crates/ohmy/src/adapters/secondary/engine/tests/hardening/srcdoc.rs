//! Canary for the `<iframe srcdoc>` finding in `docs/security.md`: with blitz-dom 0.3.0-beta.4
//! an iframe's sub-document is never populated, so its cascade never runs and a heavy `srcdoc`
//! document costs the parent a scan and nothing more.
//!
//! The cause is that the engine adapter configures no `HtmlParserProvider`, so Blitz parses a
//! sub-document with its dummy provider, which returns an empty document. Setting `srcdoc`
//! after the parse (through the mutation API) attaches an empty document the same way.
//!
//! If this fails after a Blitz upgrade or after a parser provider is configured, `srcdoc`
//! documents are now built and styled. The cascade-cost estimate then has to count the nested
//! document's sibling runs and nodes, which the parent tree does not hold (see the T27 note in
//! `PROGRESS.md`).

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions, Limits};

fn srcdoc_html(inner: &str) -> String {
    format!(
        "<iframe srcdoc=\"{}\"></iframe>",
        inner.replace('<', "&lt;").replace('>', "&gt;")
    )
}

fn sub_document_children(doc: &EngineDocument) -> Vec<usize> {
    doc.doc
        .sub_document_node_ids()
        .into_iter()
        .map(|id| {
            let sub = doc.doc.subdoc(id).expect("a sub-document");
            let sub = sub.inner();
            sub.root_node().children.len()
        })
        .collect()
}

#[test]
fn hardening_srcdoc_subdocument_is_never_populated() {
    let inner = "<style>p{color:red}</style><p>a</p><p>b</p>";
    let options = EngineOptions::default().with_limits(Limits::unlimited());
    let mut doc = EngineDocument::from_html(&srcdoc_html(inner), options.clone()).expect("parses");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(
        sub_document_children(&doc),
        [0],
        "the srcdoc document was built: the estimate must now count it"
    );

    // Set after the parse, the attribute reaches the same dummy provider.
    let mut doc = EngineDocument::from_html("<body></body>", options).expect("parses");
    let body = doc.query_selector("body").expect("query").expect("body");
    let frame = doc.append_element(body, "iframe").expect("iframe");
    doc.set_attribute(frame, "srcdoc", inner).expect("set");
    doc.resolve(0.0).expect("resolves");
    assert_eq!(
        sub_document_children(&doc),
        [0],
        "the srcdoc document was built: the estimate must now count it"
    );
}
