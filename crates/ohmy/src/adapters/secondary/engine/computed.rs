//! Reading values out of a computed style.
//!
//! The engine answers with the values it computed, as text: `12px`, `10px 20px`. These are
//! the helpers that read them, and the rules for the names the CSS shim moves a property to.

/// A computed length such as `12px`, in CSS pixels; anything else is 0.
pub(crate) fn length(value: &str) -> f32 {
    value
        .trim()
        .strip_suffix("px")
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0)
}

/// The lengths of a computed length value, in CSS pixels.
pub(crate) fn lengths(value: &str) -> Vec<f32> {
    value.split_whitespace().map(length).collect()
}

/// The custom property the shim moves the `scroll-padding` shorthand to.
const PADDING: &str = "--ohmy-scroll-padding";
/// The custom property the shim moves `scroll-padding-top` to.
const PADDING_TOP: &str = "--ohmy-scroll-padding-top";
/// The custom property the shim moves `scroll-padding-right` to.
const PADDING_RIGHT: &str = "--ohmy-scroll-padding-right";
/// The custom property the shim moves `scroll-padding-bottom` to.
const PADDING_BOTTOM: &str = "--ohmy-scroll-padding-bottom";
/// The custom property the shim moves `scroll-padding-left` to.
const PADDING_LEFT: &str = "--ohmy-scroll-padding-left";
/// The custom property the shim moves `scroll-padding-block` to.
const PADDING_BLOCK: &str = "--ohmy-scroll-padding-block";
/// The custom property the shim moves `scroll-padding-inline` to.
const PADDING_INLINE: &str = "--ohmy-scroll-padding-inline";
/// The custom property the shim moves `scroll-padding-block-start` to.
const PADDING_BLOCK_START: &str = "--ohmy-scroll-padding-block-start";
/// The custom property the shim moves `scroll-padding-block-end` to.
const PADDING_BLOCK_END: &str = "--ohmy-scroll-padding-block-end";
/// The custom property the shim moves `scroll-padding-inline-start` to.
const PADDING_INLINE_START: &str = "--ohmy-scroll-padding-inline-start";
/// The custom property the shim moves `scroll-padding-inline-end` to.
const PADDING_INLINE_END: &str = "--ohmy-scroll-padding-inline-end";

/// How much of a scrollport the `scroll-padding` of a container keeps clear on each side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct ScrollPadding {
    /// Above the scrollport.
    pub(crate) top: f32,
    /// Right of the scrollport.
    pub(crate) right: f32,
    /// Below the scrollport.
    pub(crate) bottom: f32,
    /// Left of the scrollport.
    pub(crate) left: f32,
}

/// The `scroll-padding` of a container, read from the custom properties the CSS shim moves it
/// to.
///
/// `read` gives the value of a custom property, and an empty string when it is not set. A
/// longhand wins over a shorthand, and a physical longhand over a logical one: each name
/// becomes its own custom property, so which of them was written last is lost.
///
/// The logical names are read as the physical ones they map to in a horizontal writing mode,
/// where the block axis is the vertical one and the inline axis the horizontal one.
pub(crate) fn scroll_padding(read: impl Fn(&str) -> String) -> ScrollPadding {
    let physical = sides(&read(PADDING));
    let (block_start, block_end) = ends(&read(PADDING_BLOCK));
    let (inline_start, inline_end) = ends(&read(PADDING_INLINE));
    let longhand = |name: &str| -> Option<f32> {
        let value = read(name);
        (!value.trim().is_empty()).then(|| length(&value))
    };
    ScrollPadding {
        top: first(&[
            longhand(PADDING_TOP),
            longhand(PADDING_BLOCK_START),
            physical.top,
            block_start,
        ]),
        right: first(&[
            longhand(PADDING_RIGHT),
            longhand(PADDING_INLINE_END),
            physical.right,
            inline_end,
        ]),
        bottom: first(&[
            longhand(PADDING_BOTTOM),
            longhand(PADDING_BLOCK_END),
            physical.bottom,
            block_end,
        ]),
        left: first(&[
            longhand(PADDING_LEFT),
            longhand(PADDING_INLINE_START),
            physical.left,
            inline_start,
        ]),
    }
}

/// The four sides of a `scroll-padding` shorthand: top, right, bottom and left.
struct Sides {
    /// Above the scrollport.
    top: Option<f32>,
    /// Right of the scrollport.
    right: Option<f32>,
    /// Below the scrollport.
    bottom: Option<f32>,
    /// Left of the scrollport.
    left: Option<f32>,
}

impl Sides {
    /// No side set.
    const NONE: Self = Self {
        top: None,
        right: None,
        bottom: None,
        left: None,
    };
}

/// The sides of a `scroll-padding` shorthand, which gives one, two, three or four lengths:
/// top, right, bottom and left.
fn sides(value: &str) -> Sides {
    let lengths = lengths(value);
    let at = |index: usize| lengths.get(index).copied();
    match lengths.len() {
        0 => Sides::NONE,
        1 => Sides {
            top: at(0),
            right: at(0),
            bottom: at(0),
            left: at(0),
        },
        2 => Sides {
            top: at(0),
            right: at(1),
            bottom: at(0),
            left: at(1),
        },
        3 => Sides {
            top: at(0),
            right: at(1),
            bottom: at(2),
            left: at(1),
        },
        _ => Sides {
            top: at(0),
            right: at(1),
            bottom: at(2),
            left: at(3),
        },
    }
}

/// The start and the end of a logical `scroll-padding` shorthand, which gives one or two
/// lengths.
fn ends(value: &str) -> (Option<f32>, Option<f32>) {
    let lengths = lengths(value);
    match lengths.len() {
        0 => (None, None),
        1 => (lengths.first().copied(), lengths.first().copied()),
        _ => (lengths.first().copied(), lengths.get(1).copied()),
    }
}

/// The first of `values` that is set.
fn first(values: &[Option<f32>]) -> f32 {
    values.iter().flatten().copied().next().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reader over a map of custom property values.
    fn reader(values: &[(&str, &str)]) -> impl Fn(&str) -> String {
        move |name| {
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map_or_else(String::new, |(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn a_length_is_read_in_pixels() {
        assert_eq!(length("12px"), 12.0);
        assert_eq!(length(" 12px "), 12.0);
        assert_eq!(length("auto"), 0.0);
        assert_eq!(length("2rem"), 0.0);
        assert_eq!(length("infpx"), 0.0);
    }

    #[test]
    fn a_shorthand_gives_the_sides_in_order() {
        let read = reader(&[("--ohmy-scroll-padding", "10px 20px")]);
        let padding = scroll_padding(read);
        assert_eq!(
            (padding.top, padding.right, padding.bottom, padding.left),
            (10.0, 20.0, 10.0, 20.0)
        );
    }

    #[test]
    fn a_longhand_wins_over_the_shorthand() {
        let read = reader(&[
            ("--ohmy-scroll-padding", "10px"),
            ("--ohmy-scroll-padding-top", "4px"),
        ]);
        assert_eq!(scroll_padding(read).top, 4.0);
    }

    #[test]
    fn the_logical_names_are_read_as_the_physical_ones() {
        let read = reader(&[
            ("--ohmy-scroll-padding-inline-start", "5px"),
            ("--ohmy-scroll-padding-block", "7px 9px"),
        ]);
        let padding = scroll_padding(read);
        assert_eq!(padding.left, 5.0, "the inline start is the left");
        assert_eq!(padding.top, 7.0, "the block start is the top");
        assert_eq!(padding.bottom, 9.0, "and the block end the bottom");
    }
}
