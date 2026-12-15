//! Matrix rows for properties, values, units, and functions.

use super::probe::{Row, bare, computed_changes, near, obs, page, raw, row, seen};
use super::{Effect, Observation};
use crate::domain::transform::Affine2;

fn transform(decl: &str, expect: fn(Affine2) -> bool) -> Observation {
    let (prop, value) = decl.split_once(':').expect("prop:value");
    let p = page(
        "<body><div id=t></div></body>",
        &format!("#t{{width:100px;height:100px;{decl}}}"),
    );
    let got = p.doc.transform_of(p.id("t")).expect("element");
    obs(
        bare().declaration_is_valid(prop, value),
        seen(got.is_some_and(expect)),
    )
}

fn colour(value: &str) -> Observation {
    computed_changes("color", value, "color")
}

fn width_of(css: &str, html: &str) -> f32 {
    page(html, css).w("t")
}

/// A property the CSS shim moves to a custom property because the engine drops it: alone, the
/// engine is asked about the property itself; with the shim, whether the value reaches the
/// computed style under the name it was moved to.
fn moved_changes(property: &str, value: &str, moved: &str) -> Observation {
    if raw() {
        return computed_changes(property, value, property);
    }
    let html = "<body><div id=t></div></body>";
    let base = page(html, "").computed("t", moved);
    let with = page(html, &format!("#t{{{property}:{value}}}")).computed("t", moved);
    obs(
        bare().declaration_is_valid(moved, value),
        seen(base.trim() != with.trim()),
    )
}

fn anchored() -> super::probe::Page {
    page(
        "<body><div id=a></div><div id=t></div></body>",
        "#a{anchor-name:--a;position:absolute;left:50px;top:40px;width:100px;height:20px}\
         #t{position:absolute;position-anchor:--a;top:anchor(bottom);left:anchor(left);\
         width:anchor-size(width);height:10px}",
    )
}

pub fn rows() -> Vec<Row> {
    let mut rows = vec![
        row(
            "`translate`",
            "(translate: 10px 20px)",
            "T08",
            "resolved element transform",
            || {
                transform("translate:10px 20px", |a| {
                    near(a.e, 10.0) && near(a.f, 20.0)
                })
            },
        ),
        row(
            "`scale`",
            "(scale: 2)",
            "T08",
            "resolved element transform",
            || transform("scale:2", |a| near(a.a, 2.0) && near(a.d, 2.0)),
        ),
        row(
            "`rotate`",
            "(rotate: 90deg)",
            "T08",
            "resolved element transform",
            || transform("rotate:90deg", |a| near(a.a, 0.0) && near(a.b, 1.0)),
        ),
        row(
            "`inset`",
            "(inset: 10px 20px)",
            "T08",
            "absolute box lands at 20,10 and fills the rest",
            || {
                let p = page(
                    "<body><div id=box><div id=t></div></div></body>",
                    "#box{position:relative;width:200px;height:100px}\
                 #t{position:absolute;inset:10px 20px}",
                );
                let got = p.xywh("t");
                obs(
                    bare().declaration_is_valid("inset", "10px 20px"),
                    seen(got == (20.0, 10.0, 160.0, 80.0)),
                )
            },
        ),
        row(
            "`color-mix(in srgb, ...)`",
            "(color: color-mix(in srgb, red, blue))",
            "T08",
            "computed colour differs from the default",
            || colour("color-mix(in srgb, rgb(255,0,0), rgb(0,0,255))"),
        ),
        row(
            "`rgb(r g b / a)`",
            "(color: rgb(10 20 30 / 0.5))",
            "T08",
            "computed colour differs from the default",
            || colour("rgb(10 20 30 / 0.5)"),
        ),
        row(
            "`oklch()`",
            "(color: oklch(0.7 0.1 200))",
            "T08",
            "computed colour differs from the default",
            || colour("oklch(0.7 0.1 200)"),
        ),
        row(
            "`oklab()`",
            "(color: oklab(0.7 0.1 0.1))",
            "T08",
            "computed colour differs from the default",
            || colour("oklab(0.7 0.1 0.1)"),
        ),
        row(
            "`dvh` unit",
            "(height: 50dvh)",
            "T08",
            "`50dvh` is 300 in a 600 high viewport",
            || {
                let p = page("<body><div id=t></div></body>", "#t{height:50dvh}");
                obs(
                    bare().declaration_is_valid("height", "50dvh"),
                    seen(p.h("t") == 300.0),
                )
            },
        ),
        row(
            "`lh` unit",
            "(height: 2lh)",
            "T08",
            "`2lh` is 40 with a 20px line height",
            || {
                let p = page(
                    "<body><div id=t></div></body>",
                    "#t{line-height:20px;height:2lh}",
                );
                obs(
                    bare().declaration_is_valid("height", "2lh"),
                    seen(p.h("t") == 40.0),
                )
            },
        ),
        row(
            "`position: sticky`",
            "(position: sticky)",
            "T12 (scroll state)",
            "viewport scrolled 100px; the sticky header stays at the top",
            || {
                let mut p = page(
                    "<body><div id=t></div><div id=pad></div></body>",
                    "#t{position:sticky;top:0;height:20px}#pad{height:2000px}",
                );
                p.doc
                    .doc
                    .set_viewport_scroll(blitz_dom::Point { x: 0.0, y: 100.0 });
                p.resolve(0.0);
                obs(
                    bare().declaration_is_valid("position", "sticky"),
                    seen(near(p.xywh("t").1, 0.0)),
                )
            },
        ),
        row(
            "`scroll-padding-top`",
            "(scroll-padding-top: 10px)",
            "T12 (scroll state)",
            "computed value reaches the style; scrolling itself is not exercised",
            || computed_changes("scroll-padding-top", "10px", "scroll-padding-top"),
        ),
        row(
            "`caret-color`",
            "(caret-color: red)",
            "T13 (form controls)",
            "computed value reaches the style; the caret is painted by T13",
            || computed_changes("caret-color", "red", "caret-color"),
        ),
        row(
            "`accent-color`",
            "(accent-color: red)",
            "T13 (document-forms)",
            "the engine drops the declaration; the shim moves it to `--sparklemotion-accent-color`, whose computed colour the display list paints check boxes, radio buttons and range sliders with",
            || moved_changes("accent-color", "red", "--sparklemotion-accent-color"),
        ),
        row(
            "`field-sizing: content`",
            "(field-sizing: content)",
            "T13 (document-forms)",
            "a five-line textarea with `field-sizing: content` grows past its default two rows; the shim moves the declaration to `--sparklemotion-field-sizing` and the engine sizes the field on resolve",
            || {
                let html = "<body><textarea id=t>1\n2\n3\n4\n5</textarea></body>";
                let fixed = page(html, "").h("t");
                let content = page(html, "#t{field-sizing:content}").h("t");
                let parsed = if raw() {
                    bare().declaration_is_valid("field-sizing", "content")
                } else {
                    bare().declaration_is_valid("--sparklemotion-field-sizing", "content")
                };
                obs(parsed, seen(content > fixed))
            },
        ),
    ];
    rows.extend(super::rows_timelines::rows());
    rows.extend(vec![
        row(
            "`anchor-name`",
            "(anchor-name: --a)",
            "T19 (anchor positioning)",
            "declaration parse only",
            || computed_changes("anchor-name", "--a", "anchor-name"),
        ),
        row(
            "`position-anchor`",
            "(position-anchor: --a)",
            "T19 (anchor positioning)",
            "declaration parse only",
            || computed_changes("position-anchor", "--a", "position-anchor"),
        ),
        row(
            "`anchor()`",
            "(top: anchor(bottom))",
            "T19 (anchor positioning)",
            "box with `top: anchor(bottom)` lands under its anchor at 50,60",
            || {
                let p = anchored();
                let (x, y, _, _) = p.xywh("t");
                obs(
                    bare().declaration_is_valid("top", "anchor(bottom)"),
                    seen(near(x, 50.0) && near(y, 60.0)),
                )
            },
        ),
        row(
            "`anchor-size()`",
            "(width: anchor-size(width))",
            "T19 (anchor positioning)",
            "box with `width: anchor-size(width)` is as wide as its 100px anchor",
            || {
                let p = anchored();
                obs(
                    bare().declaration_is_valid("width", "anchor-size(width)"),
                    seen(near(p.w("t"), 100.0)),
                )
            },
        ),
        row(
            "`transition-behavior: allow-discrete`",
            "(transition-behavior: allow-discrete)",
            "T14 (animations)",
            "`visibility` stays visible 0.3s into a transition to hidden",
            || {
                let css = "#t{visibility:visible;transition:visibility 1s linear allow-discrete}\
                           #t.h{visibility:hidden}";
                let mut p = page("<body><div id=t></div></body>", css);
                let t = p.id("t");
                p.doc.add_class(t, "h").expect("class");
                p.resolve(0.0);
                p.resolve(0.3);
                obs(
                    bare().declaration_is_valid("transition-behavior", "allow-discrete"),
                    seen(p.computed("t", "visibility") == "visible"),
                )
            },
        ),
        row(
            "`overlay` transition",
            "(transition: overlay 1s allow-discrete)",
            "T19 (window-integration)",
            "parses; `overlay` only matters with a top layer, which T19 adds",
            || {
                let ok = bare().declaration_is_valid("transition", "overlay 1s allow-discrete");
                obs(ok, Effect::Cannot("there is no top layer to leave yet"))
            },
        ),
        row(
            "`display` transition",
            "(transition: display 1s allow-discrete)",
            "T14 (animations)",
            "a closing element stays `display: block` 0.3s into a 1s `allow-discrete` transition",
            || {
                let mut p = page(
                    "<body><div id=t class=open></div></body>",
                    "#t{height:5px;display:none;transition:display 1s allow-discrete}\
                     #t.open{display:block}",
                );
                let t = p.id("t");
                p.resolve(1.0);
                p.doc.remove_class(t, "open").expect("closes");
                p.resolve(1.0);
                p.resolve(1.3);
                let ok = bare().declaration_is_valid("transition", "display 1s allow-discrete");
                obs(ok, seen(p.computed("t", "display") == "block"))
            },
        ),
        row(
            "`sibling-index()`",
            "(width: calc(sibling-index() * 10px))",
            "T08",
            "third child is 30px wide",
            || {
                let p = page(
                    "<body><i id=a></i><i id=b></i><i id=t></i></body>",
                    "i{display:block;height:5px}#t{width:calc(sibling-index() * 10px)}",
                );
                obs(
                    bare().declaration_is_valid("width", "calc(sibling-index() * 10px)"),
                    seen(near(p.w("t"), 30.0)),
                )
            },
        ),
        row(
            "`sibling-count()`",
            "(width: calc(sibling-count() * 10px))",
            "T08",
            "three children give 30px",
            || {
                let p = page(
                    "<body><i id=a></i><i id=b></i><i id=t></i></body>",
                    "i{display:block;height:5px}#t{width:calc(sibling-count() * 10px)}",
                );
                obs(
                    bare().declaration_is_valid("width", "calc(sibling-count() * 10px)"),
                    seen(near(p.w("t"), 30.0)),
                )
            },
        ),
        row(
            "`clip-path: polygon()`",
            "(clip-path: polygon(0 0, 100% 0, 50% 100%))",
            "T10 (raster effects)",
            "computed value reaches the style; painting is T08/T10",
            || computed_changes("clip-path", "polygon(0 0, 100% 0, 50% 100%)", "clip-path"),
        ),
        row(
            "`perspective` with `preserve-3d`",
            "(transform-style: preserve-3d)",
            "T10 (raster effects)",
            "both computed values reach the style; 3D painting is T10",
            || {
                let a = computed_changes("perspective", "100px", "perspective");
                let b = computed_changes("transform-style", "preserve-3d", "transform-style");
                obs(
                    a.parsed && b.parsed,
                    if a.effect == Effect::Yes {
                        b.effect
                    } else {
                        a.effect
                    },
                )
            },
        ),
        row(
            "`text-shadow`",
            "(text-shadow: 1px 1px red)",
            "T10 (raster effects)",
            "computed value reaches the style",
            || computed_changes("text-shadow", "1px 1px red", "text-shadow"),
        ),
        row(
            "`backdrop-filter`",
            "(backdrop-filter: blur(4px))",
            "T10 (raster effects)",
            "computed value reaches the style",
            || computed_changes("backdrop-filter", "blur(4px)", "backdrop-filter"),
        ),
        row(
            "`filter`",
            "(filter: blur(2px))",
            "T10 (raster effects)",
            "computed value reaches the style",
            || computed_changes("filter", "blur(2px)", "filter"),
        ),
        row(
            "CSS counters",
            "(counter-increment: c)",
            "T08",
            "`counter(c)` in `::before` gives the span a width",
            || {
                let p = page(
                    "<body><span id=t></span></body>",
                    "body{counter-reset:c}#t::before{counter-increment:c;content:counter(c)}",
                );
                obs(
                    bare().declaration_is_valid("counter-increment", "c"),
                    seen(p.w("t") > 0.0),
                )
            },
        ),
        row(
            "`aspect-ratio`",
            "(aspect-ratio: 2 / 1)",
            "T08",
            "100px wide at 2/1 is 50px high",
            || {
                let p = page(
                    "<body><div id=t></div></body>",
                    "#t{width:100px;aspect-ratio:2 / 1}",
                );
                obs(
                    bare().declaration_is_valid("aspect-ratio", "2 / 1"),
                    seen(near(p.h("t"), 50.0)),
                )
            },
        ),
        row(
            "`font-variation-settings`",
            "(font-variation-settings: \"wght\" 700)",
            "css-parity (variable fonts)",
            "the computed `font-variation-settings` carries the axis (with the shim, after the \
             automatic `opsz`)",
            || {
                computed_changes(
                    "font-variation-settings",
                    "\"wght\" 700",
                    "font-variation-settings",
                )
            },
        ),
        row(
            "`font-optical-sizing`",
            "(font-optical-sizing: none)",
            "css-parity (variable fonts)",
            "`none` takes the automatic `opsz` out of the computed `font-variation-settings`; the \
             engine alone parses it and never applies it",
            || computed_changes("font-optical-sizing", "none", "font-variation-settings"),
        ),
        row(
            "`text-wrap`",
            "(text-wrap: balance)",
            "T08",
            "computed value reaches the style; balancing is not measured",
            || computed_changes("text-wrap", "balance", "text-wrap-style"),
        ),
        row(
            "`::before` and `::after` generated content",
            "selector(::before)",
            "T08",
            "`content: \"abc\"` gives an empty span a width",
            || {
                let p = page(
                    "<body><span id=t></span></body>",
                    "#t::before{content:\"abc\"}",
                );
                obs(
                    bare().query_selector("span::before").is_ok(),
                    seen(p.w("t") > 0.0),
                )
            },
        ),
        row(
            "`attr()`",
            "(content: attr(data-x))",
            "T08",
            "`content: attr(data-x)` gives the span a width",
            || {
                let p = page(
                    "<body><span id=t data-x=abcdef></span></body>",
                    "#t::before{content:attr(data-x)}",
                );
                obs(
                    bare().declaration_is_valid("content", "attr(data-x)"),
                    seen(p.w("t") > 0.0),
                )
            },
        ),
        row(
            "`clamp()`/`min()`/`max()`/`calc()` with units",
            "(width: clamp(10px, 50vw, 300px))",
            "T08",
            "four widths resolve to 300, 100, 100 and 180",
            || {
                let wide = |decl: &str| {
                    width_of(
                        &format!("#o{{width:200px}}#t{{{decl}}}"),
                        "<body><div id=o><div id=t></div></div></body>",
                    )
                };
                let ok = near(wide("width:clamp(10px,50vw,300px)"), 300.0)
                    && near(wide("width:min(100px,50vw)"), 100.0)
                    && near(wide("width:max(100px,10vw)"), 100.0)
                    && near(wide("width:calc(100% - 20px)"), 180.0);
                obs(
                    bare().declaration_is_valid("width", "clamp(10px, 50vw, 300px)"),
                    seen(ok),
                )
            },
        ),
        row(
            "`<video>` with a poster",
            "",
            "T08",
            "a 100x50 box is laid out; the poster image is not observable through the API",
            || {
                let p = page(
                    "<body><video id=t width=100 height=50 poster=missing.png></video></body>",
                    "",
                );
                obs(
                    true,
                    if p.xywh("t") == (0.0, 0.0, 100.0, 50.0) {
                        Effect::Cannot(
                            "only the box size is observable; poster painting is a T08/T09 concern",
                        )
                    } else {
                        Effect::No
                    },
                )
            },
        ),
        row(
            "`scroll-snap-type`",
            "(scroll-snap-type: y mandatory)",
            "T31 (scroll-snap)",
            "the engine drops the declaration; the shim moves it to `--sparklemotion-scroll-snap-type`, which the display list builder reads to collect the snap areas of the container",
            || moved_changes("scroll-snap-type", "y mandatory", "--sparklemotion-scroll-snap-type"),
        ),
        row(
            "`scroll-snap-align`",
            "(scroll-snap-align: center)",
            "T31 (scroll-snap)",
            "the shim moves the declaration to `--sparklemotion-scroll-snap-align`, which says how each area sits in the snapport",
            || moved_changes("scroll-snap-align", "center", "--sparklemotion-scroll-snap-align"),
        ),
        row(
            "`scroll-snap-stop: always`",
            "(scroll-snap-stop: always)",
            "T31 (scroll-snap)",
            "the shim moves the declaration to `--sparklemotion-scroll-snap-stop`, which stops a scroll at the area it names",
            || moved_changes("scroll-snap-stop", "always", "--sparklemotion-scroll-snap-stop"),
        ),
    ]);
    rows
}
