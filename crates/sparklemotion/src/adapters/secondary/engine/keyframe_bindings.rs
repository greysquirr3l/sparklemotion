//! Keyframe animations of opacity and transforms that Sparklemotion runs itself as bindings, so a
//! spinner or a pulse needs no style or layout pass and no new display list per frame.
//!
//! After a cascade that follows an edit, an element running one clock-driven animation whose
//! keyframes set only `opacity`, `transform`, `translate`, `rotate` or `scale` is taken over:
//! Sparklemotion overrides its `animation-duration` with `0s`, which makes the engine skip the animation
//! while its `animation-name` stays readable, and records a [`Binding`] per property group from
//! the keyframes (implicit `from` and `to` from the element's own values). When the author\'s
//! `animation-name` changes, Sparklemotion lets go and the engine sees the new animation.
//!
//! Limits: one animation per element; the transform properties a keyframe sets must be set by
//! every keyframe that sets any; per-keyframe `animation-timing-function` is not applied; a
//! value Sparklemotion cannot read (`calc()`, 3D functions) leaves the animation with the engine.

use std::collections::BTreeMap;

use style::stylesheets::UrlExtraData;

use crate::domain::animation::{Easing, Fill, Timing};
use crate::domain::binding::{Binding, BoundValue};
use crate::domain::geometry::{Point, Px, Size};
use crate::domain::ids::NodeId;
use crate::domain::transform::Affine2;
use crate::domain::transform_list::{TransformFn, TransformParts};

use super::discrete::seconds;
use super::document::EngineDocument;
use super::error::EngineError;
use super::timelines::{parse, values};

/// The attribute on an element whose keyframe animation Sparklemotion runs.
const MARK: &str = "data-sparklemotion-keyframes";

/// The properties a bound keyframe animation may set.
const OWNED: [&str; 5] = ["opacity", "transform", "translate", "rotate", "scale"];

/// An animation Sparklemotion took from the engine, to bind once the engine has dropped it.
#[derive(Debug)]
pub(super) struct Taken {
    node: NodeId,
    timing: Timing,
    easing: Easing,
    /// Each keyframe's offsets and longhands.
    frames: Vec<(Vec<f64>, Longhands)>,
}

/// The longhands a keyframe sets, with their values.
type Longhands = Vec<(String, String)>;

/// An angle in degrees.
fn degrees(value: &str) -> Option<f32> {
    let value = value.trim();
    let number = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    // `grad` before `rad`, which it ends with.
    let units = [
        ("deg", 1.0),
        ("grad", 0.9),
        ("rad", 180.0 / std::f32::consts::PI),
        ("turn", 360.0),
    ];
    for (unit, scale) in units {
        if let Some(v) = value.strip_suffix(unit) {
            return number(v).map(|n| n * scale);
        }
    }
    number(value).filter(|v| *v == 0.0)
}

/// A length or a percentage of `basis`, in pixels.
fn length(value: &str, basis: f32) -> Option<f32> {
    let value = value.trim();
    let number = |s: &str| s.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    for (unit, scale) in [("%", basis / 100.0), ("px", 1.0)] {
        if let Some(v) = value.strip_suffix(unit) {
            return number(v).map(|n| n * scale);
        }
    }
    number(value).filter(|v| *v == 0.0)
}

/// A scale factor: a number or a percentage.
fn factor(value: &str) -> Option<f32> {
    let value = value.trim();
    if let Some(v) = value.strip_suffix('%') {
        return v.trim().parse::<f32>().ok().map(|p| p / 100.0);
    }
    value.parse::<f32>().ok().filter(|v| v.is_finite())
}

/// The arguments of `name(...)` at the start of `text`, and the rest.
fn call(text: &str) -> Option<(&str, Vec<&str>, &str)> {
    let text = text.trim_start();
    let open = text.find('(')?;
    let close = text.get(open..)?.find(')')? + open;
    let name = text.get(..open)?.trim();
    let args = text
        .get(open + 1..close)?
        .split(',')
        .map(str::trim)
        .collect();
    Some((name, args, text.get(close + 1..)?))
}

/// A `transform` value: `none` or 2D functions.
#[expect(
    clippy::many_single_char_names,
    reason = "a to f are the CSS matrix entries"
)]
fn transform_list(value: &str, size: Size) -> Option<Vec<TransformFn>> {
    let (w, h) = (size.width.0, size.height.0);
    let mut rest = value.trim();
    let mut out = Vec::new();
    if rest == "none" {
        return Some(out);
    }
    while !rest.trim().is_empty() {
        let (name, args, after) = call(rest)?;
        let arg = |i: usize| args.get(i).copied();
        out.push(match (name, args.len()) {
            ("translate", 1 | 2) => TransformFn::Translate(
                length(arg(0)?, w)?,
                arg(1).map_or(Some(0.0), |y| length(y, h))?,
            ),
            ("translateX", 1) => TransformFn::Translate(length(arg(0)?, w)?, 0.0),
            ("translateY", 1) => TransformFn::Translate(0.0, length(arg(0)?, h)?),
            ("scale", 1 | 2) => {
                let x = factor(arg(0)?)?;
                TransformFn::Scale(x, arg(1).map_or(Some(x), factor)?)
            }
            ("scaleX", 1) => TransformFn::Scale(factor(arg(0)?)?, 1.0),
            ("scaleY", 1) => TransformFn::Scale(1.0, factor(arg(0)?)?),
            ("rotate" | "rotateZ", 1) => TransformFn::Rotate(degrees(arg(0)?)?),
            ("matrix", 6) => {
                let n: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
                let [a, b, c, d, e, f] = n[..] else {
                    return None;
                };
                TransformFn::Matrix(Affine2 { a, b, c, d, e, f })
            }
            _ => return None,
        });
        rest = after;
    }
    Some(out)
}

/// The `translate` property: `none`, or one or two lengths (a third must be zero).
fn translate(value: &str, size: Size) -> Option<(f32, f32)> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts[..] {
        ["none"] | [] => Some((0.0, 0.0)),
        [x] => Some((length(x, size.width.0)?, 0.0)),
        [x, y] => Some((length(x, size.width.0)?, length(y, size.height.0)?)),
        [x, y, z] if length(z, 0.0) == Some(0.0) => {
            Some((length(x, size.width.0)?, length(y, size.height.0)?))
        }
        _ => None,
    }
}

/// The `rotate` property: `none`, an angle, or `z` and an angle.
fn rotate(value: &str) -> Option<f32> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts[..] {
        ["none"] | [] => Some(0.0),
        [angle] | ["z", angle] | ["0", "0", "1", angle] => degrees(angle),
        _ => None,
    }
}

/// The `scale` property: `none`, or one or two factors (a third must be one).
fn scale(value: &str) -> Option<(f32, f32)> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    match parts[..] {
        ["none"] | [] => Some((1.0, 1.0)),
        [s] => factor(s).map(|s| (s, s)),
        [x, y] => Some((factor(x)?, factor(y)?)),
        [x, y, z] if factor(z) == Some(1.0) => Some((factor(x)?, factor(y)?)),
        _ => None,
    }
}

/// An opacity: a number or a percentage, held to 0..=1.
fn opacity(value: &str) -> Option<f32> {
    factor(value).map(|v| v.clamp(0.0, 1.0))
}

/// The transform properties of the group a keyframe animation sets.
const PARTS: [&str; 4] = ["translate", "rotate", "scale", "transform"];

/// `parts` with the transform property `name` set to `value`.
fn with_part(
    mut parts: TransformParts,
    name: &str,
    value: &str,
    size: Size,
) -> Option<TransformParts> {
    match name {
        "translate" => parts.translate = translate(value, size)?,
        "rotate" => parts.rotate = rotate(value)?,
        "scale" => parts.scale = scale(value)?,
        "transform" => parts.list = transform_list(value, size)?,
        _ => return None,
    }
    Some(parts)
}

impl EngineDocument {
    /// After the cascade of a resolve that follows an edit: lets go of animations whose name
    /// the author changed, and takes the ones Sparklemotion can bind, which the engine drops in the next
    /// cascade. The taken ones are bound by [`bind_keyframes`](Self::bind_keyframes).
    pub(super) fn take_keyframes(&mut self, now: f64) -> Result<Vec<Taken>, EngineError> {
        if !self.wants_bindings() {
            return Ok(Vec::new());
        }
        let url = UrlExtraData(style::servo_arc::Arc::new(self.doc.url().clone()));
        let leaving = self
            .shim
            .as_ref()
            .map_or_default(|s| s.discrete.leaving_nodes());
        let held: BTreeMap<NodeId, String> = self
            .shim
            .as_ref()
            .map_or_default(|s| s.bindings.keyframed.clone());
        let mut taken = Vec::new();
        for node in self.query_selector_all("*")? {
            if leaving.contains(&node) {
                continue;
            }
            let Ok(names) = self.computed_style(node, "animation-name") else {
                continue;
            };
            if let Some(name) = held.get(&node) {
                if *name == names {
                    continue;
                }
                // The author changed the animation: it is the engine's again.
                self.remove_style_property(node, "animation-duration")?;
                self.remove_attribute(node, MARK)?;
                if let Some(state) = self.shim.as_mut() {
                    state.bindings.keyframed.remove(&node);
                    state.bindings.drop_keyframes(node);
                }
                continue;
            }
            if let Some(found) = self.bindable_animation(node, &names, &url, now) {
                self.set_style_property(node, "animation-duration", "0s")?;
                if let Some(state) = self.shim.as_mut() {
                    state.bindings.keyframed.insert(node, names);
                }
                taken.push(found);
            }
        }
        Ok(taken)
    }

    /// The animation `node` runs, when Sparklemotion can bind it.
    fn bindable_animation(
        &self,
        node: NodeId,
        names: &str,
        url: &UrlExtraData,
        _now: f64,
    ) -> Option<Taken> {
        let name = names.trim();
        if name == "none" || name.contains(',') {
            return None;
        }
        let at = |p: &str| self.computed_style(node, p).unwrap_or_default();
        if at("animation-timeline") != "auto" || at("animation-play-state") != "running" {
            return None;
        }
        let duration = seconds(&at("animation-duration"));
        if duration <= 0.0 {
            return None;
        }
        let rule = self.css_keyframes(name)?;
        let mut frames = Vec::new();
        for frame in &rule.frames {
            let offsets = frame
                .selectors
                .first()
                .map_or_default(|s| parse::keyframe_offsets(s));
            let mut text = String::new();
            for d in &frame.declarations {
                text.push_str(&d.name);
                text.push(':');
                text.push_str(&d.value);
                text.push(';');
            }
            let longhands = values::longhands(&text, url);
            if longhands.iter().any(|(n, _)| !OWNED.contains(&n.as_str())) {
                return None;
            }
            frames.push((offsets, longhands));
        }
        if frames.iter().all(|(_, l)| l.is_empty()) {
            return None;
        }
        Some(Taken {
            node,
            timing: Timing {
                duration,
                delay: seconds(&at("animation-delay")),
                iterations: parse::iterations(&at("animation-iteration-count")),
                direction: parse::direction(&at("animation-direction")),
                fill: parse::fill(&at("animation-fill-mode")),
                easing: Easing::Linear,
            },
            easing: parse::easing(&at("animation-timing-function")),
            frames,
        })
    }

    /// Marks the elements whose animations were taken, which also restyles them.
    pub(super) fn mark_keyframed(&mut self, taken: &[Taken]) -> Result<(), EngineError> {
        for animation in taken {
            self.set_attribute(animation.node, MARK, "")?;
        }
        Ok(())
    }

    /// After the cascade that dropped them from the engine: binds the animations taken, from
    /// `start`, with the element's own values under implicit keyframes. One that cannot be read
    /// goes back to the engine.
    pub(super) fn bind_keyframes(
        &mut self,
        taken: Vec<Taken>,
        start: f64,
    ) -> Result<(), EngineError> {
        for animation in taken {
            let node = animation.node;
            if let Some(bindings) = self.keyframe_bindings(&animation, start) {
                if let Some(state) = self.shim.as_mut() {
                    state.bindings.drop_keyframes(node);
                    state.bindings.add_keyframes(bindings);
                }
            } else {
                self.remove_style_property(node, "animation-duration")?;
                self.remove_attribute(node, MARK)?;
                if let Some(state) = self.shim.as_mut() {
                    state.bindings.keyframed.remove(&node);
                }
            }
        }
        Ok(())
    }

    fn keyframe_bindings(&self, animation: &Taken, start: f64) -> Option<Vec<Binding>> {
        let node = animation.node;
        let size = self.rect_of(node).ok()?.size;
        let at = |p: &str| self.computed_style(node, p).unwrap_or_default();
        let own_opacity = opacity(&at("opacity")).unwrap_or(1.0);
        let mut own = TransformParts::default();
        for part in PARTS {
            own = with_part(own, part, &at(part), size)?;
        }
        // Opacity stops, and transform stops (each keyframe that sets any transform property).
        let mut fades: Vec<(f64, f32)> = Vec::new();
        let mut moves: Vec<(f64, TransformParts)> = Vec::new();
        let mut moving: Option<Vec<&str>> = None;
        for (offsets, longhands) in &animation.frames {
            let set: Vec<&str> = longhands
                .iter()
                .map(|(n, _)| n.as_str())
                .filter(|n| PARTS.contains(n))
                .collect();
            if !set.is_empty() {
                // Every keyframe that moves must move the same properties.
                if moving.as_ref().is_some_and(|m| *m != set) {
                    return None;
                }
                moving = Some(set);
            }
            for offset in offsets {
                for (name, value) in longhands {
                    if name == "opacity" {
                        fades.retain(|(o, _)| o.total_cmp(offset).is_ne());
                        fades.push((*offset, opacity(value)?));
                    }
                }
                if moving.is_some() && longhands.iter().any(|(n, _)| PARTS.contains(&n.as_str())) {
                    let mut parts = own.clone();
                    for (name, value) in longhands {
                        if PARTS.contains(&name.as_str()) {
                            parts = with_part(parts, name, value, size)?;
                        }
                    }
                    moves.retain(|(o, _)| o.total_cmp(offset).is_ne());
                    moves.push((*offset, parts));
                }
            }
        }
        let origin = self.keyframe_origin(node);
        let bind = |mut stops: Vec<(f64, BoundValue)>, own: BoundValue| {
            stops.sort_by(|a, b| a.0.total_cmp(&b.0));
            if stops.first().is_none_or(|(o, _)| *o > 0.0) {
                stops.insert(0, (0.0, own.clone()));
            }
            if stops.last().is_none_or(|(o, _)| *o < 1.0) {
                stops.push((1.0, own));
            }
            Binding {
                node,
                start,
                timing: animation.timing,
                frames: stops,
                origin,
                keyframe_easing: animation.easing,
                holds: matches!(animation.timing.fill, Fill::Forwards | Fill::Both),
            }
        };
        let mut out = Vec::new();
        if !fades.is_empty() {
            let stops = fades
                .into_iter()
                .map(|(o, v)| (o, BoundValue::Opacity(v)))
                .collect();
            out.push(bind(stops, BoundValue::Opacity(own_opacity)));
        }
        if !moves.is_empty() {
            let stops = moves
                .into_iter()
                .map(|(o, p)| (o, BoundValue::Parts(p)))
                .collect();
            out.push(bind(stops, BoundValue::Parts(own)));
        }
        Some(out)
    }

    /// `transform-origin` in the border box, from its computed `x y` pixels.
    fn keyframe_origin(&self, node: NodeId) -> Point {
        let value = self
            .computed_style(node, "transform-origin")
            .unwrap_or_default();
        let mut px = value
            .split_whitespace()
            .map(|v| v.trim_end_matches("px").parse::<f32>().unwrap_or(0.0));
        Point::new(Px(px.next().unwrap_or(0.0)), Px(px.next().unwrap_or(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transform_values_read_as_parts() {
        let size = Size::new(Px(40.0), Px(20.0));
        assert_eq!(
            transform_list("translate(50%, 10px) rotate(0.5turn) scaleX(2)", size),
            Some(vec![
                TransformFn::Translate(20.0, 10.0),
                TransformFn::Rotate(180.0),
                TransformFn::Scale(2.0, 1.0),
            ])
        );
        assert_eq!(transform_list("rotate3d(1, 0, 0, 10deg)", size), None);
        assert_eq!(translate("-50% 4px", size), Some((-20.0, 4.0)));
        assert_eq!(rotate("90deg"), Some(90.0));
        assert_eq!(scale("150%"), Some((1.5, 1.5)));
        assert_eq!(opacity("40%"), Some(0.4));
    }
}
