//! A probe for hostile documents: each case is a one-line document that used to crash the
//! process. Run it with `cargo run -p sparklemotion --example probe_hostile --features document`.
//!
//! Every case prints what the engine did. A case that ends the process is a crash: the exit
//! code is not 0 and the last line is not `ok`.

use std::fmt::Write as _;

use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions, Limits};

fn probe(name: &str, html: &str) {
    let mut doc = match EngineDocument::from_html(html, EngineOptions::default()) {
        Ok(doc) => doc,
        Err(e) => {
            println!("{name}: refused, {e}");
            return;
        }
    };
    match doc.resolve(0.0) {
        Ok(()) => {
            let errors = doc.take_resource_errors();
            println!("{name}: ok, {} resource error(s)", errors.len());
        }
        Err(e) => println!("{name}: error, {e}"),
    }
}

fn probe_with(name: &str, html: &str, limits: Limits) {
    let mut doc =
        match EngineDocument::from_html(html, EngineOptions::default().with_limits(limits)) {
            Ok(doc) => doc,
            Err(e) => {
                println!("{name}: refused, {e}");
                return;
            }
        };
    match doc.resolve(0.0) {
        Ok(()) => println!("{name}: ok"),
        Err(e) => println!("{name}: error, {e}"),
    }
}

fn main() {
    // The three one-line documents the evaluator found.
    probe("bad url", r#"<img src="http://[">"#);
    probe("empty @import", "<style>@import ;</style>");
    probe("extreme zoom", "<div style='zoom:1e400'>x</div>");

    // The other panics.
    probe(
        "huge rowspan",
        "<table><tr><td rowspan=70000>x</td></tr></table>",
    );
    probe(
        "huge colspan",
        "<table><tr><td colspan=70000>x</td></tr></table>",
    );
    probe("self-closing divs", &"<div/>".repeat(90_000));

    // A bad URL after a comment the HTML5 tokenizer closes early.
    probe("abrupt comment", "<!--><img src='http://['>");
    probe("abrupt dash comment", "<!---><style>@import '';</style>");
    probe("bang-closed comment", "<!-- a --!><img src='http://['>");

    // The cost of sibling selectors over a wide run, which the estimate must refuse.
    let mut rules = String::new();
    for i in 0..500 {
        let _ = write!(rules, "p.a:not(.z{i}):nth-child(2n+{i}) + p{{color:red}}");
    }
    let wide = format!(
        "<style>{rules}</style><div>{}</div>",
        "<p class=a>x</p>".repeat(9_500)
    );
    probe("500 nth-child + rules over 9 500 siblings", &wide);

    // A stack that the default depth limit must survive.
    let deep = "<div>".repeat(254);
    probe_with("254 nested divs", &deep, Limits::default());

    println!("done");
}
