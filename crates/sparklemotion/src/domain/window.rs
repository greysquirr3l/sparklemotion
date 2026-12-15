//! What a document asks of the window it is in: areas that drag the window, the window's
//! material, and the window states it hears about.

use super::geometry::{Point, Px, Rect, Size};

/// The `app-region` of an element, as in Electron's `-webkit-app-region`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AppRegion {
    /// Pressing here drags the window: a custom titlebar.
    Drag,
    /// Pressing here does not, inside a drag area: the titlebar's buttons.
    NoDrag,
}

impl AppRegion {
    /// The region a computed `app-region` value names; `None` for `none` or anything else.
    ///
    /// ```
    /// use sparklemotion::domain::window::AppRegion;
    ///
    /// assert_eq!(AppRegion::parse(" drag "), Some(AppRegion::Drag));
    /// assert_eq!(AppRegion::parse("no-drag"), Some(AppRegion::NoDrag));
    /// assert_eq!(AppRegion::parse("none"), None);
    /// ```
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "drag" => Some(Self::Drag),
            "no-drag" => Some(Self::NoDrag),
            _ => None,
        }
    }
}

/// `a` with `hole` cut out: up to four rectangles, above, below, left and right of the hole.
fn subtract(a: Rect, hole: Rect) -> Vec<Rect> {
    let Some(cut) = a.intersect(hole) else {
        return vec![a];
    };
    let rect = |x: f32, y: f32, right: f32, bottom: f32| {
        Rect::new(
            Point::new(Px(x), Px(y)),
            Size::new(Px(right - x), Px(bottom - y)),
        )
    };
    let (ax, ay, ar, ab) = (a.origin.x.0, a.origin.y.0, a.right().0, a.bottom().0);
    let (cx, cy, cr, cb) = (
        cut.origin.x.0,
        cut.origin.y.0,
        cut.right().0,
        cut.bottom().0,
    );
    [
        rect(ax, ay, ar, cy),
        rect(ax, cb, ar, ab),
        rect(ax, cy, cx, cb),
        rect(cr, cy, ar, cb),
    ]
    .into_iter()
    .filter(|piece| !piece.is_empty())
    .collect()
}

/// The areas that drag the window, from each element's region in tree order.
///
/// A `drag` element adds its box and a `no-drag` element cuts its box out of what came before,
/// so a descendant overrides its ancestor.
///
/// ```
/// use sparklemotion::domain::geometry::{Point, Px, Rect};
/// use sparklemotion::domain::window::{AppRegion, drag_areas};
///
/// let titlebar = Rect::from_xywh(0.0, 0.0, 100.0, 30.0);
/// let button = Rect::from_xywh(80.0, 5.0, 15.0, 20.0);
/// let areas = drag_areas(&[(titlebar, AppRegion::Drag), (button, AppRegion::NoDrag)]);
/// let at = |x: f32, y: f32| areas.iter().any(|a| a.contains(Point::new(Px(x), Px(y))));
/// assert!(at(10.0, 10.0));
/// assert!(!at(85.0, 10.0));
/// ```
#[must_use]
pub fn drag_areas(regions: &[(Rect, AppRegion)]) -> Vec<Rect> {
    let mut areas: Vec<Rect> = Vec::new();
    for (rect, region) in regions {
        if rect.is_empty() {
            continue;
        }
        match region {
            AppRegion::Drag => areas.push(*rect),
            AppRegion::NoDrag => {
                areas = areas
                    .into_iter()
                    .flat_map(|area| subtract(area, *rect))
                    .collect();
            }
        }
    }
    areas
}

/// The material behind a window, from `<meta name="sparklemotion-window-material" content="..">`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum WindowMaterial {
    /// Plain transparency: the desktop shows through where the document is translucent.
    Transparent,
    /// The content behind the window, blurred (macOS vibrancy, Windows acrylic).
    Blurred,
    /// Windows 11 Mica.
    Mica,
    /// Windows 11 Mica Alt.
    MicaAlt,
}

impl WindowMaterial {
    /// The material a `content` value names; `None` for anything else, which leaves the window
    /// opaque.
    ///
    /// ```
    /// use sparklemotion::domain::window::WindowMaterial;
    ///
    /// assert_eq!(WindowMaterial::parse("mica-alt"), Some(WindowMaterial::MicaAlt));
    /// assert_eq!(WindowMaterial::parse("velvet"), None);
    /// ```
    #[must_use]
    pub fn parse(content: &str) -> Option<Self> {
        match content.trim().to_ascii_lowercase().as_str() {
            "transparent" => Some(Self::Transparent),
            "blurred" => Some(Self::Blurred),
            "mica" => Some(Self::Mica),
            "mica-alt" => Some(Self::MicaAlt),
            _ => None,
        }
    }
}

/// Whether the window is being presented, as the Page Visibility API reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Visibility {
    /// At least part of the window is shown.
    Visible,
    /// The window is minimised, on another space, or fully covered.
    Hidden,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(regions: &[(Rect, AppRegion)]) -> f32 {
        drag_areas(regions)
            .iter()
            .map(|r| r.size.width.0 * r.size.height.0)
            .sum()
    }

    #[test]
    fn values_parse_and_anything_else_is_none() {
        assert_eq!(AppRegion::parse("DRAG"), Some(AppRegion::Drag));
        assert_eq!(AppRegion::parse(""), None);
        assert_eq!(
            WindowMaterial::parse(" Blurred"),
            Some(WindowMaterial::Blurred)
        );
        assert_eq!(WindowMaterial::parse("mica"), Some(WindowMaterial::Mica));
        assert_eq!(
            WindowMaterial::parse("transparent"),
            Some(WindowMaterial::Transparent)
        );
        assert_eq!(WindowMaterial::parse("opaque"), None);
        assert_ne!(Visibility::Visible, Visibility::Hidden);
    }

    #[test]
    fn holes_are_cut_and_descendants_win() {
        let bar = Rect::from_xywh(0.0, 0.0, 100.0, 30.0);
        let buttons = Rect::from_xywh(60.0, 0.0, 40.0, 30.0);
        let grip = Rect::from_xywh(70.0, 10.0, 10.0, 10.0);
        assert_eq!(area(&[(bar, AppRegion::Drag)]), 3000.0);
        assert_eq!(
            area(&[(bar, AppRegion::Drag), (buttons, AppRegion::NoDrag)]),
            1800.0
        );
        // A drag handle inside the buttons drags again.
        assert_eq!(
            area(&[
                (bar, AppRegion::Drag),
                (buttons, AppRegion::NoDrag),
                (grip, AppRegion::Drag)
            ]),
            1900.0
        );
        assert_eq!(area(&[(buttons, AppRegion::NoDrag)]), 0.0);
    }
}
