//! CSS anchor positioning, the subset Sparklemotion implements, for top-layer elements (open popovers
//! and modal dialogs).
//!
//! Stylo's servo build drops anchor positioning, so the CSS shim moves `anchor-name`,
//! `position-anchor` and every inset or size declaration that uses `anchor()` or
//! `anchor-size()` to `--sparklemotion-*` custom properties. After layout, this pass finds each
//! top-layer element's anchor (the element whose `anchor-name` matches its `position-anchor`,
//! else the button that opened it), replaces `anchor(side)` and `anchor-size(axis)` with pixels
//! from the anchor's laid-out box, and writes the results as inline declarations; one more
//! layout places the element. A top-layer element is `position: fixed`, so the values are in
//! viewport coordinates.
//!
//! Supported: `anchor([<name>] <side>[, <fallback>])` with the sides `top`, `bottom`, `left`,
//! `right`, `start`, `end`, `center` and percentages, and `anchor-size([<name>] width | height
//! | inline | block)`, anywhere in the values of `top`, `right`, `bottom`, `left`, `width`,
//! `height` and their `min-` and `max-` forms, including inside `calc()`. Not supported:
//! `position-area`, `position-try`, and anchoring an element that is not in the top layer.

use std::collections::HashMap;

use crate::domain::geometry::Rect;
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;

/// The declarations an anchor can set.
const PROPERTIES: [&str; 10] = [
    "top",
    "right",
    "bottom",
    "left",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
];

/// The declarations the pass wrote on each element, so it rewrites only what changed and
/// removes them when the element leaves the top layer.
#[derive(Debug, Default)]
pub(super) struct Anchored {
    written: HashMap<NodeId, Vec<(&'static str, String)>>,
}

impl Anchored {
    pub(super) fn is_empty(&self) -> bool {
        self.written.is_empty()
    }
}

/// Whether a property measures along the vertical axis.
fn vertical(property: &str) -> bool {
    property.ends_with("top") || property.ends_with("bottom") || property.ends_with("height")
}

/// Where along the anchor a side keyword falls, from 0 (start) to 1 (end), on `vertical`.
fn fraction(side: &str, vertical: bool) -> Option<f32> {
    let side = side.trim().to_ascii_lowercase();
    if let Some(percent) = side.strip_suffix('%') {
        return percent.trim().parse::<f32>().ok().map(|p| p / 100.0);
    }
    match (side.as_str(), vertical) {
        ("top", true) | ("left", false) | ("start" | "self-start", _) => Some(0.0),
        ("bottom", true) | ("right", false) | ("end" | "self-end", _) => Some(1.0),
        ("center", _) => Some(0.5),
        _ => None,
    }
}

/// The text inside the parentheses that start at `open`, and the index after the closing one.
fn group(text: &str, open: usize) -> Option<(&str, usize)> {
    let mut depth = 0_usize;
    for (at, c) in text.get(open..)?.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let end = open + at;
                    return Some((text.get(open + 1..end)?, end + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// What the pass knows while it rewrites one element's values.
struct Geometry<'a> {
    /// The anchor of the element, by default.
    anchor: Option<Rect>,
    /// Anchors by name, for `anchor(--name side)`.
    named: &'a HashMap<String, Rect>,
    viewport: (f32, f32),
}

impl Geometry<'_> {
    /// The anchor `args` names, or the default one; and the rest of the arguments.
    fn pick<'s>(&self, args: &'s str) -> (Option<Rect>, &'s str) {
        let args = args.trim();
        if args.starts_with("--") {
            let (name, rest) = args.split_once(char::is_whitespace).unwrap_or((args, ""));
            return (self.named.get(name).copied(), rest);
        }
        (self.anchor, args)
    }

    /// `anchor(args)` in pixels for `property`; `None` when it does not resolve and has no
    /// fallback.
    fn anchor(&self, args: &str, property: &str) -> Option<String> {
        let (main, fallback) = match args.split_once(',') {
            Some((main, fallback)) => (main, Some(fallback.trim())),
            None => (args, None),
        };
        let vertical = vertical(property);
        let (anchor, side) = self.pick(main);
        let resolved = anchor.zip(fraction(side, vertical)).map(|(rect, share)| {
            let (edge, length, extent) = if vertical {
                (rect.origin.y.0, rect.size.height.0, self.viewport.1)
            } else {
                (rect.origin.x.0, rect.size.width.0, self.viewport.0)
            };
            let at = length.mul_add(share, edge);
            // `right` and `bottom` count from the far edge of the containing block.
            if property == "right" || property == "bottom" {
                extent - at
            } else {
                at
            }
        });
        resolved.map_or_else(|| fallback.map(str::to_owned), |px| Some(format!("{px}px")))
    }

    /// `anchor-size(args)` in pixels.
    fn anchor_size(&self, args: &str, property: &str) -> Option<String> {
        let (main, fallback) = match args.split_once(',') {
            Some((main, fallback)) => (main, Some(fallback.trim())),
            None => (args, None),
        };
        let (anchor, axis) = self.pick(main);
        let axis = axis.trim().to_ascii_lowercase();
        let height = match axis.as_str() {
            "height" | "block" | "self-block" => true,
            "width" | "inline" | "self-inline" => false,
            "" => vertical(property),
            _ => return fallback.map(str::to_owned),
        };
        anchor.map_or_else(
            || fallback.map(str::to_owned),
            |rect| {
                let length = if height {
                    rect.size.height.0
                } else {
                    rect.size.width.0
                };
                Some(format!("{length}px"))
            },
        )
    }

    /// `value` with every `anchor()` and `anchor-size()` replaced; `None` when one does not
    /// resolve.
    fn substitute(&self, value: &str, property: &str) -> Option<String> {
        let mut out = String::with_capacity(value.len());
        let mut rest = value;
        loop {
            let Some(at) = rest.find("anchor") else {
                out.push_str(rest);
                return Some(out);
            };
            let (before, from) = rest.split_at(at);
            out.push_str(before);
            let (sized, open) = if from.starts_with("anchor-size(") {
                (true, "anchor-size".len())
            } else if from.starts_with("anchor(") {
                (false, "anchor".len())
            } else {
                out.push_str("anchor");
                rest = from.get("anchor".len()..)?;
                continue;
            };
            let (args, end) = group(from, open)?;
            let replaced = if sized {
                self.anchor_size(args, property)?
            } else {
                self.anchor(args, property)?
            };
            out.push_str(&replaced);
            rest = from.get(end..)?;
        }
    }
}

impl EngineDocument {
    /// The `--sparklemotion-*` value the shim moved `property` of `node` to, when it uses an anchor.
    fn anchored_value(&self, node: NodeId, property: &str) -> Option<String> {
        let value = self
            .computed_style(node, &format!("--sparklemotion-{property}"))
            .ok()?;
        let value = value.trim();
        value.contains("anchor").then(|| value.to_owned())
    }

    /// A border box in viewport coordinates.
    fn viewport_rect(&self, node: NodeId) -> Option<Rect> {
        let rect = self.rect_of(node).ok()?;
        let scroll = self.viewport_scroll();
        Some(Rect::from_xywh(
            rect.origin.x.0 - scroll.x.0,
            rect.origin.y.0 - scroll.y.0,
            rect.size.width.0,
            rect.size.height.0,
        ))
    }

    /// The elements that name themselves anchors, by name.
    fn named_anchors(&self) -> Result<HashMap<String, Rect>, EngineError> {
        let mut anchors = HashMap::new();
        for node in self.query_selector_all("*")? {
            let Ok(names) = self.computed_style(node, "--sparklemotion-anchor-name") else {
                continue;
            };
            if names.trim().is_empty() {
                continue;
            }
            let Some(rect) = self.viewport_rect(node) else {
                continue;
            };
            for name in names
                .split(',')
                .map(str::trim)
                .filter(|n| n.starts_with("--"))
            {
                anchors.insert(name.to_owned(), rect);
            }
        }
        Ok(anchors)
    }

    /// Places each top-layer element against its anchor. Returns true when a declaration
    /// changed, which needs one more layout.
    pub(super) fn position_anchored(&mut self) -> Result<bool, EngineError> {
        let elements = self.top_layer();
        if elements.is_empty() && self.anchored.is_empty() {
            return Ok(false);
        }
        let named = self.named_anchors()?;
        let viewport = (
            self.media().viewport.width().get(),
            self.media().viewport.height().get(),
        );
        let mut changed = false;
        for node in elements {
            let anchor = self
                .computed_style(node, "--sparklemotion-position-anchor")
                .ok()
                .and_then(|name| named.get(name.trim()).copied())
                .or_else(|| {
                    self.top_layer
                        .invoker(node)
                        .and_then(|invoker| self.viewport_rect(invoker))
                });
            let geometry = Geometry {
                anchor,
                named: &named,
                viewport,
            };
            let values: Vec<(&'static str, String)> = PROPERTIES
                .iter()
                .filter_map(|property| {
                    let value = self.anchored_value(node, property)?;
                    Some((*property, geometry.substitute(&value, property)?))
                })
                .collect();
            changed |= self.write_anchored(node, values)?;
        }
        Ok(changed)
    }

    /// Writes `values` on `node`, removing what an earlier pass wrote and no longer applies.
    fn write_anchored(
        &mut self,
        node: NodeId,
        values: Vec<(&'static str, String)>,
    ) -> Result<bool, EngineError> {
        let before = self.anchored.written.remove(&node).unwrap_or_default();
        if before == values {
            if !values.is_empty() {
                self.anchored.written.insert(node, values);
            }
            return Ok(false);
        }
        for (property, _) in &before {
            if !values.iter().any(|(p, _)| p == property) {
                self.remove_style_property(node, property)?;
            }
        }
        for (property, value) in &values {
            if !before.contains(&(*property, value.clone())) {
                self.set_style_property(node, property, value)?;
            }
        }
        if !values.is_empty() {
            self.anchored.written.insert(node, values);
        }
        Ok(true)
    }

    /// Removes what the pass wrote on `node`, which left the top layer.
    pub(super) fn release_anchored(&mut self, node: NodeId) -> Result<(), EngineError> {
        for (property, _) in self.anchored.written.remove(&node).unwrap_or_default() {
            self.remove_style_property(node, property)?;
        }
        Ok(())
    }

    /// True while an element is placed against an anchor, whose position moves when the
    /// document scrolls.
    #[must_use]
    pub fn has_anchored(&self) -> bool {
        !self.anchored.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(named: &HashMap<String, Rect>) -> Geometry<'_> {
        Geometry {
            anchor: Some(Rect::from_xywh(10.0, 20.0, 100.0, 40.0)),
            named,
            viewport: (800.0, 600.0),
        }
    }

    #[test]
    fn anchor_functions_become_pixels() {
        let named = HashMap::from([("--far".to_owned(), Rect::from_xywh(500.0, 0.0, 50.0, 10.0))]);
        let g = geometry(&named);
        assert_eq!(
            g.substitute("anchor(bottom)", "top").as_deref(),
            Some("60px")
        );
        assert_eq!(
            g.substitute("anchor(left)", "left").as_deref(),
            Some("10px")
        );
        assert_eq!(
            g.substitute("anchor(right)", "right").as_deref(),
            Some("690px")
        );
        assert_eq!(g.substitute("anchor(50%)", "top").as_deref(), Some("40px"));
        assert_eq!(
            g.substitute("calc(anchor(bottom) + 4px)", "top").as_deref(),
            Some("calc(60px + 4px)")
        );
        assert_eq!(
            g.substitute("anchor-size(width)", "min-width").as_deref(),
            Some("100px")
        );
        assert_eq!(
            g.substitute("anchor(--far left)", "left").as_deref(),
            Some("500px")
        );
        assert_eq!(
            g.substitute("anchor(--none top, 7px)", "top").as_deref(),
            Some("7px")
        );
        assert_eq!(g.substitute("anchor(--none top)", "top"), None);
        assert_eq!(
            g.substitute("anchor(left)", "top"),
            None,
            "a horizontal side on top"
        );
    }
}
