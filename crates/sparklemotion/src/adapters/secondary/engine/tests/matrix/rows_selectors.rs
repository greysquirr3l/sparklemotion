//! Matrix rows for selectors and pseudo-classes.

use super::probe::{Row, obs, page, row, seen};
use crate::domain::element_state::ElementState;

/// Sets every state the caller can supply, then looks for a match. A selector that never
/// matches under any of them is ignored by the engine.
fn tried_every_state(
    html: &str,
    css: &str,
    selector: &str,
    extra_attr: Option<(&str, &str)>,
) -> super::Observation {
    let mut p = page(html, css);
    let t = p.id("t");
    if let Some((name, value)) = extra_attr {
        p.doc.set_attribute(t, name, value).expect("attr");
    }
    for state in ElementState::ALL {
        p.doc.set_state(t, state, true).ok();
    }
    p.resolve(0.0);
    obs(
        p.doc.query_selector(selector).is_ok(),
        seen(p.h("t") == 50.0),
    )
}

/// A fresh control does not match; once the user has interacted with it, it does.
fn user_validity(html: &str, css: &str, selector: &str) -> super::Observation {
    let mut p = page(html, css);
    let fresh = p.h("t") == 10.0;
    let t = p.id("t");
    p.doc.mark_interacted(t);
    p.resolve(0.1);
    obs(
        p.doc.query_selector(selector).is_ok(),
        seen(fresh && p.h("t") == 50.0),
    )
}

pub fn rows() -> Vec<Row> {
    vec![
        row(
            "`:has()`",
            "selector(:has(a))",
            "T12 (selectors)",
            "`div:has(> .x)` resizes only the div that has the block child, and again when the class is added later",
            || {
                let mut p = page(
                    "<body><div id=a><div class=x></div></div><div id=b><div id=i></div></div></body>",
                    "div{height:10px}div:has(> .x){height:50px}",
                );
                let layout = p.h("a") == 50.0 && p.h("b") == 10.0;
                let i = p.id("i");
                p.doc.add_class(i, "x").expect("class");
                p.resolve(0.1);
                obs(
                    p.doc.query_selector("div:has(> .x)").is_ok(),
                    seen(layout && p.h("b") == 50.0),
                )
            },
        ),
        row(
            "`:focus-within`",
            "selector(:focus-within)",
            "T17 (css-shim)",
            "focus set on a child; the parent matches only through the shim's `data-sparklemotion-focus-within` mirror",
            || {
                let mut p = page(
                    "<body><div id=a><input id=i></div></body>",
                    "div{height:10px}div:focus-within{height:50px}",
                );
                let i = p.id("i");
                p.doc
                    .set_state(i, ElementState::Focus, true)
                    .expect("focus");
                p.resolve(0.0);
                obs(
                    p.doc.query_selector("div:focus-within").is_ok(),
                    seen(p.h("a") == 50.0),
                )
            },
        ),
        row(
            "`:focus-visible`",
            "selector(:focus-visible)",
            "T17 (css-shim)",
            "focus and focus-visible set on a button; it matches only through the shim's `data-sparklemotion-focus-visible` mirror",
            || {
                let mut p = page(
                    "<body><button id=t>x</button></body>",
                    "button{display:block;box-sizing:border-box;height:10px}button:focus-visible{height:50px}",
                );
                let t = p.id("t");
                p.doc
                    .set_state(t, ElementState::Focus, true)
                    .expect("focus");
                p.doc
                    .set_state(t, ElementState::FocusVisible, true)
                    .expect("ring");
                p.resolve(0.0);
                obs(
                    p.doc.query_selector("button:focus-visible").is_ok(),
                    seen(p.h("t") == 50.0),
                )
            },
        ),
        row(
            "`:placeholder-shown`",
            "selector(:placeholder-shown)",
            "T13 (document-forms)",
            "an empty input with a placeholder matches through the shim's `data-sparklemotion-placeholder-shown` mirror, and stops once it has a value",
            || {
                let mut p = page(
                    "<body><input id=t placeholder=x></body>",
                    "input{display:block;box-sizing:border-box;height:10px}\
                     input:placeholder-shown{height:50px}",
                );
                let shown = p.h("t") == 50.0;
                let t = p.id("t");
                p.doc.set_attribute(t, "value", "typed").expect("value");
                p.resolve(0.1);
                obs(
                    p.doc.query_selector("input:placeholder-shown").is_ok(),
                    seen(shown && p.h("t") == 10.0),
                )
            },
        ),
        row(
            "`:user-invalid`",
            "selector(:user-invalid)",
            "T13 (document-forms)",
            "a required empty input matches through the shim's `data-sparklemotion-user-invalid` mirror only after the user interacted with it",
            || {
                user_validity(
                    "<body><input id=t required></body>",
                    "input{display:block;box-sizing:border-box;height:10px}\
                     input:user-invalid{height:50px}",
                    "input:user-invalid",
                )
            },
        ),
        row(
            "`:user-valid`",
            "selector(:user-valid)",
            "T13 (document-forms)",
            "a valid input matches through the shim's `data-sparklemotion-user-valid` mirror only after the user interacted with it",
            || {
                user_validity(
                    "<body><input id=t value=ok></body>",
                    "input{display:block;box-sizing:border-box;height:10px}\
                     input:user-valid{height:50px}",
                    "input:user-valid",
                )
            },
        ),
        row(
            "`:popover-open`",
            "selector(:popover-open)",
            "T19 (popover)",
            "a popover element with `open` and every state set never matches",
            || {
                tried_every_state(
                    "<body><div id=t popover></div></body>",
                    "#t{display:block;height:10px}#t:popover-open{height:50px}",
                    "#t:popover-open",
                    Some(("open", "")),
                )
            },
        ),
    ]
}
