//! The input of a backdrop filter: the backdrop inside the element's box, extended past it.
//!
//! Filter Effects 2 hands a backdrop filter only what lies behind the element's border box, so
//! a blur near the edge must not pull in what lies outside it, and must not fade where the
//! input ends either. Chrome reflects the input at its edge before filtering: against
//! `chrome/effects/backdrop-filter-root.html` in the conformance harness, reflecting leaves
//! 1,879 pixels more than 2 levels off (at most 12), repeating the edge pixel 14,192 (at most
//! 53), and letting the blur fade 18,543 (at most 104).

use tiny_skia::{Pixmap, PremultipliedColorU8};

/// A device-pixel rectangle inside a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Area {
    pub(super) x: u32,
    pub(super) y: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

/// Where coordinate `at` of a `size`-pixel span reads from, reflecting at both ends without
/// repeating the edge pixel: -1 reads 1, and `size` reads `size - 2`.
const fn reflect(at: i64, size: i64) -> i64 {
    let last = size - 1;
    if last <= 0 {
        return 0;
    }
    let period = 2 * last;
    let folded = at.rem_euclid(period);
    if folded > last {
        period - folded
    } else {
        folded
    }
}

/// `area` of `layer` with `reach` more pixels on every side, reflected from inside it. `None`
/// for an empty area or one that does not fit the layer.
pub(super) fn padded(layer: &Pixmap, area: Area, reach: u32) -> Option<Pixmap> {
    if area.width == 0
        || area.height == 0
        || area.x.checked_add(area.width)? > layer.width()
        || area.y.checked_add(area.height)? > layer.height()
    {
        return None;
    }
    let width = area.width.checked_add(reach.checked_mul(2)?)?;
    let height = area.height.checked_add(reach.checked_mul(2)?)?;
    let mut out = Pixmap::new(width, height)?;
    let from = layer.pixels();
    let stride = usize::try_from(layer.width()).ok()?;
    let (reach, w, h) = (
        i64::from(reach),
        i64::from(area.width),
        i64::from(area.height),
    );
    let row_len = usize::try_from(width).ok()?;
    // Every row reflects its columns the same way, so the source column of each output column
    // is worked out once. The middle of a row, where nothing reflects, is one slice copy.
    let columns = (0..row_len)
        .map(|column| {
            let sx = reflect(i64::try_from(column).ok()? - reach, w) + i64::from(area.x);
            usize::try_from(sx).ok()
        })
        .collect::<Option<Vec<usize>>>()?;
    let pad = usize::try_from(reach).ok()?;
    let inner = usize::try_from(area.width).ok()?;
    let first = usize::try_from(area.x).ok()?;
    for (row, line) in out.pixels_mut().chunks_mut(row_len).enumerate() {
        let sy = reflect(i64::try_from(row).ok()? - reach, h) + i64::from(area.y);
        let base = usize::try_from(sy).ok()?.checked_mul(stride)?;
        let source = from.get(base..base.checked_add(stride)?)?;
        let (left, rest) = line.split_at_mut_checked(pad)?;
        let (middle, right) = rest.split_at_mut_checked(inner)?;
        middle.copy_from_slice(source.get(first..first.checked_add(inner)?)?);
        let edges = left
            .iter_mut()
            .zip(&columns)
            .chain(right.iter_mut().zip(columns.get(pad + inner..)?));
        for (pixel, column) in edges {
            *pixel = source
                .get(*column)
                .copied()
                .unwrap_or(PremultipliedColorU8::TRANSPARENT);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3x1 layer whose red channel is 10, 20, 30.
    fn ramp() -> Pixmap {
        let mut layer = Pixmap::new(3, 1).expect("pixmap");
        for (i, pixel) in layer.pixels_mut().iter_mut().enumerate() {
            let red = u8::try_from(10 * (i + 1)).expect("small");
            *pixel = PremultipliedColorU8::from_rgba(red, 0, 0, 255).expect("premultiplied");
        }
        layer
    }

    fn reds(pixmap: &Pixmap) -> Vec<u8> {
        pixmap.pixels().iter().map(|p| p.red()).collect()
    }

    #[test]
    fn the_input_is_reflected_at_its_edge() {
        let whole = Area {
            x: 0,
            y: 0,
            width: 3,
            height: 1,
        };
        let out = padded(&ramp(), whole, 2).expect("pads");
        assert_eq!((out.width(), out.height()), (7, 5));
        assert_eq!(&reds(&out)[..7], [30, 20, 10, 20, 30, 20, 10]);
        assert_eq!(
            &reds(&out)[7..14],
            [30, 20, 10, 20, 30, 20, 10],
            "rows reflect too"
        );
    }

    #[test]
    fn only_the_area_is_read() {
        let middle = Area {
            x: 1,
            y: 0,
            width: 1,
            height: 1,
        };
        let out = padded(&ramp(), middle, 1).expect("pads");
        assert_eq!(&reds(&out)[..3], [20, 20, 20], "neither neighbour leaks in");
        let outside = Area {
            x: 2,
            y: 0,
            width: 2,
            height: 1,
        };
        assert!(padded(&ramp(), outside, 1).is_none());
    }
}
