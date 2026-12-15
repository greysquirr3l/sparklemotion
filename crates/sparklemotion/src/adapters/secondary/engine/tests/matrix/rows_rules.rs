//! Matrix rows for at-rules and nesting.

use super::probe::{Row, near, obs, page, raw, row, seen};
use crate::domain::viewport::{MediaFeatures, MotionPreference};

/// Whether `@starting-style` reached Sparklemotion (kept by the engine, or taken out by the shim), and
/// the opacity of `#t` at `at`, after resolving at 0 and then at the given time.
fn opacity_after(css: &str, at: f64) -> (bool, f32) {
    let mut p = page("<body><div id=t></div></body>", css);
    p.resolve(at);
    let value = p.computed("t", "opacity").parse().unwrap_or(f32::NAN);
    let kept = if raw() {
        p.rule(&[1])
            .or_else(|| p.rule(&[0]))
            .is_some_and(|t| t.contains("starting-style"))
    } else {
        p.extracted(true)
    };
    (kept, value)
}

pub fn rows() -> Vec<Row> {
    vec![
        row(
            "CSS nesting",
            "selector(&)",
            "T08",
            "`&.n` nested in `#t` raises the box",
            || {
                let p = page(
                    "<body><div id=t class=n></div></body>",
                    "#t{height:10px;&.n{height:50px}}",
                );
                let kept = p.rule(&[0]).is_some_and(|text| text.contains('&'));
                obs(kept, seen(p.h("t") == 50.0))
            },
        ),
        row(
            "`@starting-style`",
            "",
            "T14 (animations)",
            "opacity transitions from the starting value, half way at 0.5s",
            || {
                let css = "#t{opacity:1;transition:opacity 1s linear}\
                       @starting-style{#t{opacity:0}}";
                let (parsed, value) = opacity_after(css, 0.5);
                obs(parsed, seen(value > 0.1 && value < 0.9))
            },
        ),
        row(
            "nested `@starting-style`",
            "",
            "T14 (animations)",
            "same, with the rule nested inside `#t`",
            || {
                let css = "#t{opacity:1;transition:opacity 1s linear;@starting-style{opacity:0}}";
                let mut p = page("<body><div id=t></div></body>", css);
                let parsed = if raw() {
                    p.rule(&[0, 0])
                        .is_some_and(|t| t.contains("starting-style"))
                } else {
                    p.extracted(true)
                };
                p.resolve(0.5);
                let value: f32 = p.computed("t", "opacity").parse().unwrap_or(f32::NAN);
                obs(parsed, seen(value > 0.1 && value < 0.9))
            },
        ),
        row(
            "`@supports` rule",
            "(display: flex)",
            "T08",
            "a true condition applies, a false one and `not` of it behave",
            || {
                let p = page(
                    "<body><div id=t></div></body>",
                    "#t{height:1px;width:1px}\
                 @supports (display:flex){#t{height:50px}}\
                 @supports (no-such-property:1){#t{width:77px}}\
                 @supports not (no-such-property:1){#t{width:60px}}",
                );
                let kept = p.rule(&[1]).is_some();
                obs(kept, seen(p.h("t") == 50.0 && near(p.w("t"), 60.0)))
            },
        ),
        row(
            "`@media (prefers-reduced-motion)`",
            "",
            "T14 (animations)",
            "caller sets `reduce`; the engine never matches either value, the shim answers both from the caller",
            || {
                let css = "#t{height:1px}\
                       @media (prefers-reduced-motion: reduce){#t{height:50px}}\
                       @media (prefers-reduced-motion: no-preference){#t{width:50px}}";
                let mut p = page("<body><div id=t></div></body>", css);
                p.doc
                    .set_media(MediaFeatures {
                        motion: MotionPreference::Reduce,
                        ..MediaFeatures::default()
                    })
                    .expect("media");
                p.resolve(0.0);
                // The shim replaces the condition, so with it the rule only has to survive.
                let kept = p
                    .rule(&[1])
                    .is_some_and(|t| !raw() || t.contains("prefers-reduced-motion"));
                let applied = p.h("t") == 50.0;
                obs(kept, seen(applied))
            },
        ),
        row(
            "`@property`",
            "",
            "T14 (animations)",
            "an unset typed property takes its registered initial value",
            || {
                let p = page(
                    "<body><div id=t></div></body>",
                    "@property --n{syntax:\"<number>\";inherits:false;initial-value:3}\
                 #t{height:5px;width:calc(var(--n) * 10px)}",
                );
                let kept = p.rule(&[0]).is_some_and(|t| t.contains("@property"));
                obs(kept, seen(near(p.w("t"), 30.0)))
            },
        ),
        row(
            "`@container` with `container-type`",
            "",
            "T08",
            "a child restyles when its 300px container passes `min-width: 200px`",
            || {
                let p = page(
                    "<body><div id=c><div id=t></div></div></body>",
                    "#c{container-type:inline-size;width:300px}#t{height:10px}\
                 @container (min-width:200px){#t{height:50px}}",
                );
                let kept = if raw() {
                    p.rule(&[2]).is_some()
                } else {
                    p.extracted(false)
                };
                obs(kept, seen(p.h("t") == 50.0))
            },
        ),
    ]
}
