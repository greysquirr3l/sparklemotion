//! Matrix rows for scroll-driven animations: each scrolls a page and reads an animated value,
//! with no time passing.

use super::Observation;
use super::probe::{Row, bare, obs, page, raw, row, seen};
use crate::domain::geometry::{Point, Px};

/// A 400px scroller holding a 10px element `t` at its top and a 100px subject `v` 1010px down,
/// and an element `o` outside it. The scroller can scroll 1710px; `v`'s cover range is
/// 610..1110px of it and its contain range 710..1010px.
const HTML: &str = "<body><div id=s><div id=t></div><div style='height:1000px'></div>\
    <div id=v></div><div style='height:1000px'></div></div><div id=o></div></body>";

const CSS: &str = "#s{height:400px;overflow-y:auto}#t,#o{height:10px}#v{height:100px}\
    @keyframes f{from{opacity:0}to{opacity:1}}";

/// Whether, with `css` added and the scroller at `y`, `read`'s opacity is half way. `declared`
/// is the declaration that has to parse: through the shim a dropped property is asked about as
/// the custom property it moves to.
fn half_way(declared: (&str, &str), css: &str, y: f32, read: &str) -> Observation {
    let mut p = page(HTML, &format!("{CSS}{css}"));
    let s = p.id("s");
    p.doc
        .scroll_to(s, Point::new(Px(0.0), Px(y)))
        .expect("scrolls");
    p.resolve(0.0);
    let opacity: f32 = p.computed(read, "opacity").parse().unwrap_or(f32::NAN);
    let (property, value) = declared;
    let moved = format!("--sparklemotion-{property}");
    let parsed = if raw() || property == "animation-timeline" {
        bare().declaration_is_valid(property, value)
    } else {
        bare().declaration_is_valid(&moved, value)
    };
    obs(parsed, seen((opacity - 0.5).abs() < 1e-3))
}

pub fn rows() -> Vec<Row> {
    vec![
        row(
            "`scroll-timeline-name`",
            "(scroll-timeline-name: --s)",
            "T14 (animations)",
            "a named scroll timeline is half way at half the scroll range",
            || {
                half_way(
                    ("scroll-timeline-name", "--s"),
                    "#s{scroll-timeline-name:--s}\
                     #t{animation:f linear both;animation-timeline:--s}",
                    855.0,
                    "t",
                )
            },
        ),
        row(
            "`animation-timeline`",
            "(animation-timeline: scroll())",
            "T14 (animations)",
            "`scroll()` follows the nearest scroller, and a duration does not put it on the clock",
            || {
                half_way(
                    ("animation-timeline", "scroll()"),
                    "#t{animation:f 1s linear both;animation-timeline:scroll()}",
                    855.0,
                    "t",
                )
            },
        ),
        row(
            "`animation-range`",
            "(animation-range: entry 0% exit 100%)",
            "T14 (animations)",
            "`0 100px` is half way at 50px of scroll",
            || {
                half_way(
                    ("animation-range", "0 100px"),
                    "#t{animation:f linear both;animation-timeline:scroll();\
                     animation-range:0 100px}",
                    50.0,
                    "t",
                )
            },
        ),
        row(
            "view() timeline",
            "(animation-timeline: view())",
            "T14 (animations)",
            "half way through its cover range as the subject crosses the scrollport",
            || {
                half_way(
                    ("animation-timeline", "view()"),
                    "#v{animation:f linear both;animation-timeline:view()}",
                    860.0,
                    "v",
                )
            },
        ),
        row(
            "view() named ranges (entry, cover, contain, exit)",
            "(animation-range: contain 0% cover 50%)",
            "T14 (animations)",
            "`contain 0% contain 100%` is half way in the middle of the contain range",
            || {
                half_way(
                    ("animation-range", "contain 0% contain 100%"),
                    "#v{animation:f linear both;animation-timeline:view();\
                     animation-range:contain 0% contain 100%}",
                    860.0,
                    "v",
                )
            },
        ),
        row(
            "`timeline-scope`",
            "(timeline-scope: --s)",
            "T14 (animations)",
            "an element outside the scroller reads a view timeline hoisted to `body`",
            || {
                half_way(
                    ("timeline-scope", "--v"),
                    "body{timeline-scope:--v}#v{view-timeline-name:--v}\
                     #o{animation:f linear both;animation-timeline:--v}",
                    860.0,
                    "o",
                )
            },
        ),
    ]
}
