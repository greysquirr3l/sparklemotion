//! No script ever runs, and nothing a script URL or script element names is fetched.
//!
//! The engine has no script runtime to turn off: blitz-dom is built without one and no crate
//! in the workspace depends on a JavaScript engine. These tests check the consequences a
//! document could otherwise rely on.

use super::support::{MapLoader, options};
use crate::adapters::secondary::engine::{EngineDocument, Limits, LoadError};
use crate::domain::geometry::{Point, Px};

const HOSTILE: &str = "<!doctype html><html><head>\
    <script>document.body.innerHTML = '<h1 id=pwned>x</h1>'; fetch('embedded://app/exfil.txt');</script>\
    <script src='evil.js'></script>\
    <script src='javascript:alert(1)'></script>\
    <script type=module src='embedded://app/module.js'></script>\
    <link rel=preload as=script href='preload.js'>\
    <style>#t{height:20px}</style>\
    </head><body onload=\"fetch('embedded://app/onload.txt')\" onerror=\"alert(1)\">\
    <div id=t onclick=\"fetch('embedded://app/click.txt')\" onmouseover=\"alert(1)\" \
         onfocus=\"alert(1)\" style='width:100px'>text</div>\
    <a id=link href='javascript:fetch(\"embedded://app/href.txt\")'>go</a>\
    <form action='javascript:alert(1)'><button id=b formaction='javascript:alert(2)'>x</button></form>\
    <iframe src='javascript:alert(1)'></iframe>\
    <iframe srcdoc='<script>fetch(\"embedded://app/srcdoc.txt\")</script>'></iframe>\
    <object data='javascript:alert(1)'></object>\
    <embed src='javascript:alert(1)'>\
    <img src='javascript:alert(1)' onerror=\"fetch('embedded://app/img-onerror.txt')\">\
    <noscript><img src='embedded://app/noscript.png'></noscript>\
    <svg onload=\"alert(1)\"><script>alert(1)</script><a href='javascript:alert(1)'><text>x</text></a></svg>\
    </body></html>";

#[test]
fn hardening_script_nothing_runs_and_nothing_script_related_is_fetched() {
    let loader = MapLoader::default();
    let mut doc = EngineDocument::from_html(HOSTILE, options(&loader, Limits::default()))
        .expect("a hostile document is still a document");
    doc.resolve(0.0).expect("resolve");

    // The script would have replaced the body; it did not run.
    assert!(doc.element_by_id("pwned").is_none(), "script text ran");
    let t = doc.element_by_id("t").expect("#t");
    assert_eq!(
        doc.rect_of(t).expect("box").size.height.0,
        20.0,
        "the page is the markup it said"
    );

    // Events reach no handler: the attributes are inert text.
    let centre = Point::new(Px(50.0), Px(10.0));
    assert_eq!(doc.node_at_point(centre), Ok(Some(t)));
    doc.set_state(t, crate::domain::element_state::ElementState::Hover, true)
        .expect("state");
    doc.resolve(0.1).expect("resolve");
    doc.flush_styles(0.2).expect("resolve");

    let errors = doc.take_resource_errors();
    // Only resources a markup element asked for are even attempted. A `javascript:` URL stops
    // at the URL check and a script element's `src` is never requested.
    let asked = loader.calls();
    let script_errors = errors
        .iter()
        .filter(|e| matches!(e, LoadError::ScriptUrl { url: _ }))
        .count();
    assert!(
        script_errors >= 1,
        "javascript: URLs are recorded as refused: {errors:?}"
    );
    assert!(
        errors.iter().all(|e| !matches!(
            e,
            LoadError::Io { url: _, kind: _ } | LoadError::OutsideRoot { url: _ }
        )),
        "{errors:?}"
    );
    for forbidden in [
        "evil.js",
        "module.js",
        "preload.js",
        "exfil.txt",
        "onload.txt",
        "click.txt",
        "href.txt",
        "srcdoc.txt",
        "img-onerror.txt",
    ] {
        assert!(
            !errors.iter().any(|e| e.to_string().contains(forbidden)),
            "{forbidden} was requested: {errors:?}"
        );
    }
    // Every request that did reach the loader is a resource a plain element names; here that
    // is at most the noscript image and the object/embed/iframe targets, never a script.
    assert!(asked <= 1, "the loader was asked {asked} times");
}

#[test]
fn hardening_script_a_script_element_and_handlers_leave_the_tree_untouched() {
    let without = "<body><div id=a><p>one</p></div></body>";
    let with = "<body><div id=a onclick='x()' onmouseover='y()'><script>z()</script><p>one</p></div>\
                <script src=missing.js></script></body>";
    let mut plain =
        EngineDocument::from_html(without, options(&MapLoader::default(), Limits::default()))
            .expect("parses");
    let mut scripted =
        EngineDocument::from_html(with, options(&MapLoader::default(), Limits::default()))
            .expect("parses");
    plain.resolve(0.0).expect("resolve");
    scripted.resolve(0.0).expect("resolve");
    let height = |d: &EngineDocument| {
        d.rect_of(d.element_by_id("a").expect("a"))
            .expect("box")
            .size
            .height
            .0
    };
    assert_eq!(
        height(&plain),
        height(&scripted),
        "script elements take no space"
    );
    assert_eq!(
        scripted.take_resource_errors(),
        [],
        "missing.js was never requested"
    );
}

#[test]
fn hardening_script_no_javascript_engine_is_in_the_dependency_graph() {
    let lock = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    // A packaged crate has no lockfile above it; the workspace test run always does.
    let Ok(text) = std::fs::read_to_string(lock) else {
        return;
    };
    let names: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .filter_map(|l| l.strip_suffix('"'))
        .collect();
    assert!(names.contains(&"blitz-dom"), "the lock lists the engine");
    for engine in [
        "boa_engine",
        "rquickjs",
        "quick-js",
        "rusty_v8",
        "v8",
        "deno_core",
        "mozjs",
        "mozjs_sys",
        "spidermonkey",
        "duktape",
        "duktape_sys",
        "rhai",
        "mlua",
        "wasmtime",
        "wasmer",
        "javascriptcore",
        "javascriptcore-rs",
        "nova_vm",
        "starlight",
    ] {
        assert!(
            !names.contains(&engine),
            "{engine} is in the dependency graph"
        );
    }
}
