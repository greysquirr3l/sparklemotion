//! Images, placed as the native painter places them: sized by `object-fit`, centred in their
//! box (the initial `object-position`), cut to the box and its corner radii.

use tiny_skia::{FillRule as SkFillRule, FilterQuality, Mask, Pattern, SpreadMode, Transform};

use super::{Canvas, multiply, shapes};
use crate::adapters::secondary::raster::image;
use crate::domain::geometry::{Px, Rect, RoundedRect, Size};
use crate::domain::image::ImageItem;

impl Canvas<'_> {
    /// An image that is missing or does not decode draws nothing, as in the native painter.
    pub(super) fn image(&mut self, item: &ImageItem) {
        let Some(picture) = self.resources.image(item.resource).and_then(image::pixmap) else {
            return;
        };
        let (Some(natural_w), Some(natural_h)) = (side(picture.width()), side(picture.height()))
        else {
            return;
        };
        let container = item.rect;
        let size = item
            .fit
            .fitted(container.size, Size::new(Px(natural_w), Px(natural_h)));
        let (w, h) = (size.width.get(), size.height.get());
        let left = container.origin.x.get() + (container.size.width.get() - w) / 2.0;
        let top = container.origin.y.get() + (container.size.height.get() - h) / 2.0;
        // Only the part of the painted image inside the box shows; outside it a pad shader
        // would smear the edge pixels.
        let Some(shown) = Rect::from_xywh(left, top, w, h).intersect(container) else {
            return;
        };
        let Some(area) = shapes::rect(shown) else {
            return;
        };
        let placed = Transform::from_row(w / natural_w, 0.0, 0.0, h / natural_h, left, top);
        let shader = Pattern::new(
            picture.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            placed,
        );
        if item.radii.is_zero() {
            self.fill_shader(&area, shader, SkFillRule::Winding);
            return;
        }
        let rounded = RoundedRect::new(container, item.radii);
        let Some(corners) = shapes::rounded_rect(&rounded) else {
            return;
        };
        let (width, height) = self
            .layers
            .last()
            .map_or((0, 0), |p| (p.width(), p.height()));
        let Some(mut cut) = Mask::new(width, height) else {
            self.refused = true;
            return;
        };
        cut.fill_path(&corners, SkFillRule::Winding, true, self.transform);
        if let Some(clip) = &self.mask {
            multiply(&mut cut, clip);
        }
        let outer = self.mask.replace(cut);
        self.fill_shader(&area, shader, SkFillRule::Winding);
        self.mask = outer;
    }
}

/// An image side as a float, exact. `None` for a side past 65535 pixels.
fn side(pixels: u32) -> Option<f32> {
    u16::try_from(pixels).ok().map(f32::from)
}
