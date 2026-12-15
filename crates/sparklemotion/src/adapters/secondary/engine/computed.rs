//! Reading values out of a computed style.
//!
//! The engine answers with the values it computed, as text: `12px`, `10px 20px`. These are
//! the helpers that read them, and the rules for the names the CSS shim moves a property to.

pub mod length;

use self::length::{Bases, components, resolve};

/// The custom property the shim moves the `scroll-padding` shorthand to.
const PADDING: &str = "--sparklemotion-scroll-padding";
/// The custom property the shim moves `scroll-padding-top` to.
const PADDING_TOP: &str = "--sparklemotion-scroll-padding-top";
/// The custom property the shim moves `scroll-padding-right` to.
const PADDING_RIGHT: &str = "--sparklemotion-scroll-padding-right";
/// The custom property the shim moves `scroll-padding-bottom` to.
const PADDING_BOTTOM: &str = "--sparklemotion-scroll-padding-bottom";
/// The custom property the shim moves `scroll-padding-left` to.
const PADDING_LEFT: &str = "--sparklemotion-scroll-padding-left";
/// The custom property the shim moves `scroll-padding-block` to.
const PADDING_BLOCK: &str = "--sparklemotion-scroll-padding-block";
/// The custom property the shim moves `scroll-padding-inline` to.
const PADDING_INLINE: &str = "--sparklemotion-scroll-padding-inline";
/// The custom property the shim moves `scroll-padding-block-start` to.
const PADDING_BLOCK_START: &str = "--sparklemotion-scroll-padding-block-start";
/// The custom property the shim moves `scroll-padding-block-end` to.
const PADDING_BLOCK_END: &str = "--sparklemotion-scroll-padding-block-end";
/// The custom property the shim moves `scroll-padding-inline-start` to.
const PADDING_INLINE_START: &str = "--sparklemotion-scroll-padding-inline-start";
/// The custom property the shim moves `scroll-padding-inline-end` to.
const PADDING_INLINE_END: &str = "--sparklemotion-scroll-padding-inline-end";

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
pub(crate) fn scroll_padding(read: impl Fn(&str) -> String, bases: &Bases) -> ScrollPadding {
    let physical = sides(&read(PADDING), bases);
    let (block_start, block_end) = ends(&read(PADDING_BLOCK), bases, false);
    let (inline_start, inline_end) = ends(&read(PADDING_INLINE), bases, true);
    let longhand = |name: &str, horizontal: bool| one(&read(name), bases, horizontal);
    ScrollPadding {
        top: first(&[
            longhand(PADDING_TOP, false),
            longhand(PADDING_BLOCK_START, false),
            physical.top,
            block_start,
        ]),
        right: first(&[
            longhand(PADDING_RIGHT, true),
            longhand(PADDING_INLINE_END, true),
            physical.right,
            inline_end,
        ]),
        bottom: first(&[
            longhand(PADDING_BOTTOM, false),
            longhand(PADDING_BLOCK_END, false),
            physical.bottom,
            block_end,
        ]),
        left: first(&[
            longhand(PADDING_LEFT, true),
            longhand(PADDING_INLINE_START, true),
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

/// The sides the `scroll-padding` shorthand gives, which gives one, two, three or four
/// lengths: top, right, bottom and left.
///
/// A percentage is a share of the scrollport, so the horizontal and the vertical sides read
/// the same length against different bases.
fn sides(value: &str, bases: &Bases) -> Sides {
    let Some(parts) = components(value) else {
        return Sides::NONE;
    };
    let vertical = |index: usize| {
        parts
            .get(index)
            .and_then(|value| resolve(value, bases, false))
    };
    let horizontal = |index: usize| {
        parts
            .get(index)
            .and_then(|value| resolve(value, bases, true))
    };
    match parts.len() {
        1 => Sides {
            top: vertical(0),
            right: horizontal(0),
            bottom: vertical(0),
            left: horizontal(0),
        },
        2 => Sides {
            top: vertical(0),
            right: horizontal(1),
            bottom: vertical(0),
            left: horizontal(1),
        },
        3 => Sides {
            top: vertical(0),
            right: horizontal(1),
            bottom: vertical(2),
            left: horizontal(1),
        },
        4 => Sides {
            top: vertical(0),
            right: horizontal(1),
            bottom: vertical(2),
            left: horizontal(3),
        },
        _ => Sides::NONE,
    }
}

/// The start and the end of a logical `scroll-padding` shorthand, which gives one or two
/// lengths.
fn ends(value: &str, bases: &Bases, horizontal: bool) -> (Option<f32>, Option<f32>) {
    let Some(parts) = components(value) else {
        return (None, None);
    };
    let side = |index: usize| {
        parts
            .get(index)
            .and_then(|value| resolve(value, bases, horizontal))
    };
    match parts.len() {
        1 => (side(0), side(0)),
        2 => (side(0), side(1)),
        _ => (None, None),
    }
}

/// The length a longhand gives, or `None` when it gives none.
fn one(value: &str, bases: &Bases, horizontal: bool) -> Option<f32> {
    let parts = components(value)?;
    let [only] = parts.as_slice() else {
        return None;
    };
    resolve(only, bases, horizontal)
}

/// The first of `values` that is set.
fn first(values: &[Option<f32>]) -> f32 {
    values.iter().flatten().copied().next().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::geometry::{Px, Size};

    /// The bases the tests resolve against.
    fn bases() -> Bases {
        Bases {
            scrollport: Size::new(Px(200.0), Px(100.0)),
            viewport: Size::new(Px(800.0), Px(600.0)),
            font_size: 20.0,
            root_font_size: 16.0,
        }
    }

    /// The length a value holds, on the vertical axis.
    fn vertical(value: &str) -> Option<f32> {
        let parts = components(value)?;
        let [only] = parts.as_slice() else {
            return None;
        };
        resolve(only, &bases(), false)
    }

    /// The length a value holds, on the horizontal axis.
    fn horizontal(value: &str) -> Option<f32> {
        let parts = components(value)?;
        let [only] = parts.as_slice() else {
            return None;
        };
        resolve(only, &bases(), true)
    }

    #[test]
    fn a_length_is_read_in_pixels() {
        assert_eq!(vertical("12px"), Some(12.0));
        assert_eq!(vertical(" 12px "), Some(12.0));
        assert_eq!(vertical("auto"), None);
        assert_eq!(vertical("2ex"), None);
        assert_eq!(vertical("infpx"), None);
    }

    #[test]
    fn a_percentage_is_a_share_of_the_base() {
        assert_eq!(
            vertical("10%"),
            Some(10.0),
            "a tenth of the scrollport height"
        );
        assert_eq!(horizontal("10%"), Some(20.0), "and a fifth of its width");
    }

    #[test]
    fn a_font_size_is_the_base_of_an_em_and_a_rem() {
        assert_eq!(vertical("2em"), Some(40.0), "twice the element's font size");
        assert_eq!(vertical("2rem"), Some(32.0), "twice the root's");
    }

    #[test]
    fn a_calculation_is_the_arithmetic_it_spells_out() {
        assert_eq!(vertical("calc(10px + 5px)"), Some(15.0));
        assert_eq!(vertical("calc(2 * 10px)"), Some(20.0));
        assert_eq!(vertical("calc(10px / 4)"), Some(2.5));
        assert_eq!(
            vertical("calc(10% + 5px)"),
            Some(15.0),
            "a tenth of the height"
        );
        assert_eq!(vertical("calc((10px + 5px) * 2)"), Some(30.0));
    }

    #[test]
    fn a_calculation_that_does_not_hold_a_length_is_not_one() {
        assert_eq!(vertical("calc(10px + 5)"), None, "a number and a length");
        assert_eq!(vertical("calc(10px / 2px)"), None, "a length by a length");
        assert_eq!(vertical("calc(10px / 0)"), None, "a division by nothing");
        assert_eq!(vertical("calc(100%-20px)"), None, "the minus needs a space");
        assert_eq!(vertical("calc(10px 5px)"), None, "two lengths");
    }

    #[test]
    fn a_comparison_function_takes_the_smallest_or_the_largest() {
        assert_eq!(vertical("min(10px, 30px)"), Some(10.0), "the smallest");
        assert_eq!(vertical("max(10px, 30px)"), Some(30.0), "the largest");
        assert_eq!(
            vertical("min(10%, 30px)"),
            Some(10.0),
            "a tenth of the height"
        );
        assert_eq!(vertical("max(10%, 30px)"), Some(30.0));
        assert_eq!(
            vertical("min(10px, 30px, 20px)"),
            Some(10.0),
            "of three too"
        );
    }

    #[test]
    fn a_clamp_takes_the_value_between_its_bounds() {
        assert_eq!(vertical("clamp(10px, 20px, 30px)"), Some(20.0), "the value");
        assert_eq!(
            vertical("clamp(10px, 5px, 30px)"),
            Some(10.0),
            "the bound below"
        );
        assert_eq!(
            vertical("clamp(10px, 40px, 30px)"),
            Some(30.0),
            "the bound above"
        );
        assert_eq!(
            vertical("clamp(30px, 20px, 10px)"),
            Some(30.0),
            "and the minimum wins when the bounds are in the wrong order"
        );
    }

    #[test]
    fn a_comparison_function_nests_inside_a_calculation() {
        assert_eq!(vertical("calc(min(10px, 30px) + 5px)"), Some(15.0));
        assert_eq!(vertical("calc(10px + max(2px, 5px))"), Some(15.0));
        assert_eq!(vertical("calc(clamp(10px, 20px, 30px) * 2)"), Some(40.0));
    }

    #[test]
    fn a_comparison_function_that_does_not_hold_a_length_is_not_one() {
        assert_eq!(vertical("min()"), None, "a comparison needs an argument");
        assert_eq!(vertical("clamp(10px, 20px)"), None, "a clamp needs three");
        assert_eq!(vertical("clamp(10px, 20px, 30px, 40px)"), None);
        assert_eq!(vertical("min(10px, 2)"), None, "a length and a number");
        assert_eq!(vertical("min(10px)"), Some(10.0), "one argument is enough");
    }

    #[test]
    fn a_negative_length_is_not_a_padding() {
        assert_eq!(vertical("-10px"), None);
        assert_eq!(vertical("calc(10px - 20px)"), None);
    }

    #[test]
    fn a_value_holds_one_part_per_component() {
        let parts = components("10px 20% calc(1px + 1px)").expect("three parts");
        assert_eq!(parts.len(), 3);
        assert_eq!(components("10px bogus"), None);
    }

    #[test]
    fn a_shorthand_that_names_too_many_sides_is_not_read() {
        let read = reader(&[("--sparklemotion-scroll-padding", "10px 20px 30px 40px 50px")]);
        let padding = scroll_padding(read, &bases());
        assert_eq!(padding.top, 0.0, "the shorthand gives at most four sides");
    }

    #[test]
    fn a_shorthand_gives_the_sides_in_order() {
        let read = reader(&[("--sparklemotion-scroll-padding", "10px 20px")]);
        let padding = scroll_padding(read, &bases());
        assert_eq!(
            (padding.top, padding.right, padding.bottom, padding.left),
            (10.0, 20.0, 10.0, 20.0)
        );
    }

    #[test]
    fn a_longhand_wins_over_the_shorthand() {
        let read = reader(&[
            ("--sparklemotion-scroll-padding", "10px"),
            ("--sparklemotion-scroll-padding-top", "4px"),
        ]);
        assert_eq!(scroll_padding(read, &bases()).top, 4.0);
    }

    #[test]
    fn the_logical_names_are_read_as_the_physical_ones() {
        let read = reader(&[
            ("--sparklemotion-scroll-padding-inline-start", "5px"),
            ("--sparklemotion-scroll-padding-block", "7px 9px"),
        ]);
        let padding = scroll_padding(read, &bases());
        assert_eq!(padding.left, 5.0, "the inline start is the left");
        assert_eq!(padding.top, 7.0, "the block start is the top");
        assert_eq!(padding.bottom, 9.0, "and the block end the bottom");
    }

    /// A reader over a map of custom property values.
    fn reader(values: &[(&str, &str)]) -> impl Fn(&str) -> String {
        move |name| {
            values
                .iter()
                .find(|(key, _)| *key == name)
                .map_or_else(String::new, |(_, value)| (*value).to_owned())
        }
    }
}
