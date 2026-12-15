//! `box-shadow`, as CSS Backgrounds 3 (7.1) draws it.
//!
//! An outset shadow is the border box moved by the offset and grown by the spread, blurred,
//! and shown only outside the border box. An inset shadow is everything inside the padding box
//! except that box moved and shrunk by the spread, blurred, and shown only inside it. The blur
//! is a gaussian with a deviation of half the blur radius.

use tiny_skia::{
    FillRule as SkFillRule, Mask, Path as SkPath, PathBuilder, Pixmap, PixmapPaint, Transform,
};

use super::{Canvas, multiply, shapes};
use crate::adapters::secondary::raster::filter::{self, Similarity};
use crate::domain::fill::Fill;
use crate::domain::geometry::{CornerRadii, Px, Radius, Rect, RoundedRect};
use crate::domain::region::Outset;
use crate::domain::shadow::{BoxShadowItem, ShadowKind, ShadowLayer};

impl Canvas<'_> {
    /// The layers last to first, so the first listed ends up on top.
    pub(super) fn box_shadow(&mut self, item: &BoxShadowItem) {
        for layer in item.layers.iter().rev() {
            let shape = match layer.kind {
                ShadowKind::Outset => outset_shape(&item.shape, layer),
                ShadowKind::Inset => inset_shape(&item.shape, layer),
            };
            let Some(shape) = shape else {
                continue;
            };
            let Some(owner) = shapes::rounded_rect(&item.shape) else {
                continue;
            };
            self.shadow(&shape, &owner, layer);
        }
    }

    /// Paints `shape` in the layer's colour, blurred, then shows it outside `owner` for an
    /// outset shadow and inside it for an inset one.
    fn shadow(&mut self, shape: &SkPath, owner: &SkPath, layer: &ShadowLayer) {
        let (width, height) = self
            .layers
            .last()
            .map_or((0, 0), |p| (p.width(), p.height()));
        let sigma = layer.blur.get().max(0.0) / 2.0;
        let space = if sigma > 0.0 {
            Similarity::of(self.transform)
        } else {
            Similarity::of(Transform::identity())
        };
        let (Some(space), Some(pixmap), Some(mut cut)) =
            (space, Pixmap::new(width, height), Mask::new(width, height))
        else {
            self.refused = true;
            return;
        };
        self.layers.push(pixmap);
        let clip = self.mask.take();
        self.paint_path(
            shape,
            &Fill::Solid(layer.color),
            Rect::default(),
            SkFillRule::EvenOdd,
        );
        self.mask = clip;
        let Some(mut painted) = self.layers.pop() else {
            return;
        };
        filter::blur(&mut painted, sigma * space.scale);
        cut.fill_path(owner, SkFillRule::Winding, true, self.transform);
        if layer.kind == ShadowKind::Outset {
            cut.invert();
        }
        if let Some(clip) = &self.mask {
            multiply(&mut cut, clip);
        }
        if let Some(target) = self.target() {
            target.draw_pixmap(
                0,
                0,
                painted.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                Some(&cut),
            );
        }
    }
}

/// The box moved by the offset and grown by the spread, its radii grown as 7.1.1 says.
fn outset_shape(owner: &RoundedRect, layer: &ShadowLayer) -> Option<SkPath> {
    let spread = layer.spread.get();
    let grown = Outset::uniform(spread).grow(moved(owner.rect, layer));
    let radii = map_radii(owner.radii, |r| spread_radius(r, spread));
    shapes::rounded_rect(&RoundedRect::new(grown, radii))
}

/// Everything around the box moved by the offset and shrunk by the spread: an even-odd ring
/// from far enough out that the blur never sees its outer edge.
fn inset_shape(owner: &RoundedRect, layer: &ShadowLayer) -> Option<SkPath> {
    let spread = layer.spread.get();
    let moved_by = layer.offset_x.get().abs() + layer.offset_y.get().abs();
    let reach = layer.blur.get().max(0.0).mul_add(1.5, moved_by) + spread.abs() + 1.0;
    let outer = shapes::rect(Outset::uniform(reach).grow(owner.rect))?;
    let hole_rect = Outset::uniform(-spread).grow(moved(owner.rect, layer));
    let radii = map_radii(owner.radii, |r| spread_radius(r, -spread));
    let mut builder = PathBuilder::new();
    builder.push_path(&outer);
    // A spread wider than the box leaves no hole: the whole box is in shadow.
    if let Some(hole) = shapes::rounded_rect(&RoundedRect::new(hole_rect, radii)) {
        builder.push_path(&hole);
    }
    builder.finish()
}

fn moved(rect: Rect, layer: &ShadowLayer) -> Rect {
    Rect::from_xywh(
        rect.origin.x.get() + layer.offset_x.get(),
        rect.origin.y.get() + layer.offset_y.get(),
        rect.size.width.get(),
        rect.size.height.get(),
    )
}

fn map_radii(radii: CornerRadii, f: impl Fn(f32) -> f32) -> CornerRadii {
    let each = |r: Radius| Radius {
        x: Px(f(r.x.get())),
        y: Px(f(r.y.get())),
    };
    CornerRadii {
        top_left: each(radii.top_left),
        top_right: each(radii.top_right),
        bottom_right: each(radii.bottom_right),
        bottom_left: each(radii.bottom_left),
    }
}

/// A corner radius after a spread (CSS Backgrounds 3, 7.1.1). Growing, a radius smaller than
/// the spread grows by less than the spread, so a square corner stays square and a slightly
/// round one does not balloon; shrinking, it loses the spread and stops at zero.
fn spread_radius(radius: f32, spread: f32) -> f32 {
    if radius <= 0.0 {
        return 0.0;
    }
    if spread <= 0.0 {
        return (radius + spread).max(0.0);
    }
    let ratio = radius / spread;
    if ratio < 1.0 {
        spread.mul_add(1.0 + (ratio - 1.0).powi(3), radius)
    } else {
        radius + spread
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spread_grows_round_corners_and_keeps_square_ones() {
        assert!(
            spread_radius(0.0, 10.0).abs() < f32::EPSILON,
            "square stays square"
        );
        assert!(
            (spread_radius(20.0, 10.0) - 30.0).abs() < 1e-5,
            "large radii grow by the spread"
        );
        // r = 5, s = 10: 5 + 10 * (1 - 0.125) = 13.75.
        assert!((spread_radius(5.0, 10.0) - 13.75).abs() < 1e-4);
        assert!(
            (spread_radius(5.0, -10.0)).abs() < f32::EPSILON,
            "shrinking stops at zero"
        );
        assert!((spread_radius(15.0, -10.0) - 5.0).abs() < 1e-5);
    }
}
