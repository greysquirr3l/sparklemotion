//! The `placeholder` of an empty text field.
//!
//! Blitz lays out a field's value with a Parley editor and draws nothing for its
//! `placeholder`, and it never computes `::placeholder` styles. The builder lays the
//! placeholder out with a copy of the field's own editor, so it has the field's font, size,
//! line height and width, and paints it where the value would be. An author `::placeholder`
//! rule reaches it through the CSS shim, which moves its declarations onto the field as
//! `--sparklemotion-placeholder-<property>`: `color` (else Chrome's `#757575`), `opacity`, `font-style`
//! and `font-weight` are read.
//!
//! The layout needs a font context, and Blitz keeps its own private. The document gives Blitz
//! one with a shared collection (`engine/fonts.rs`) and keeps a clone here, so every
//! `@font-face` font Blitz registers, under the family the rule names and after WOFF decoding,
//! is found here too. A placeholder that is only white space draws nothing, as in Chrome.

use std::sync::Mutex;

use blitz_dom::Node;
use blitz_dom::node::{TextBrush, TextInputData};
use parley::fontique::{FontStyle, FontWeight};
use parley::{FontContext, LayoutContext, StyleProperty};

use super::Ctx;
use super::text;
use crate::adapters::secondary::css_shim::PLACEHOLDER_PREFIX;
use crate::domain::color::Rgba;
use crate::domain::geometry::Point;
use crate::domain::item::DisplayItem;

/// The font and layout contexts placeholders are laid out with.
pub(in crate::adapters::secondary::engine) struct Contexts {
    font: FontContext,
    layout: LayoutContext<TextBrush>,
}

impl Contexts {
    /// Contexts that lay out with `font`, a clone of the document's font context.
    pub(in crate::adapters::secondary::engine) fn new(font: FontContext) -> Self {
        Self {
            font,
            layout: LayoutContext::new(),
        }
    }
}

/// A document's placeholder contexts.
pub(in crate::adapters::secondary::engine) type Shared = Mutex<Contexts>;

/// Chrome's placeholder colour where no author rule sets one.
const DEFAULT_COLOR: Rgba = Rgba::srgb(117.0 / 255.0, 117.0 / 255.0, 117.0 / 255.0, 1.0);

/// Paints `node`'s placeholder at `origin` when its value is empty. True when it painted.
pub(super) fn paint(ctx: &mut Ctx<'_>, node: &Node, input: &TextInputData, origin: Point) -> bool {
    if !input.editor.raw_text().is_empty() {
        return false;
    }
    let Some(placeholder) = node
        .attr(blitz_dom::local_name!("placeholder"))
        .filter(|p| !p.trim().is_empty())
    else {
        return false;
    };
    // A single-line field shows the placeholder on one line, as it does its value.
    let text = if input.is_multiline {
        placeholder.to_owned()
    } else {
        placeholder.replace(['\n', '\r'], " ")
    };
    let style = Style::of(ctx, node);
    let mut editor = (*input.editor).clone();
    editor.set_text(&text);
    if let Some(slant) = style.slant {
        editor.edit_styles().insert(StyleProperty::FontStyle(slant));
    }
    if let Some(weight) = style.weight {
        editor
            .edit_styles()
            .insert(StyleProperty::FontWeight(weight));
    }
    let layout = {
        let Ok(mut contexts) = ctx.placeholders.lock() else {
            return false;
        };
        let contexts = &mut *contexts;
        editor
            .layout(&mut contexts.font, &mut contexts.layout)
            .clone()
    };
    let start = ctx.items.len();
    // The runs belong to the field; their colour is the placeholder's.
    let _clip_runs = text::emit_layout(ctx, &layout, node.id, origin);
    for item in ctx.items.get_mut(start..).unwrap_or_default() {
        if let DisplayItem::GlyphRun(run) = item {
            run.color = style.color;
        }
    }
    true
}

/// What an author `::placeholder` rule set, read back from the field.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Style {
    /// The colour, with `opacity` applied.
    color: Rgba,
    slant: Option<FontStyle>,
    weight: Option<FontWeight>,
}

impl Style {
    fn of(ctx: &Ctx<'_>, node: &Node) -> Self {
        // Asking an unstyled node for a value trips an assertion in Stylo.
        if node.primary_styles().is_none() {
            return Self::read(&|_| String::new());
        }
        Self::read(&|property| {
            ctx.doc
                .resolved_style_value(node.id, &format!("{PLACEHOLDER_PREFIX}{property}"))
        })
    }

    /// The style from each `::placeholder` property's value, as `value` gives it.
    fn read(value: &dyn Fn(&str) -> String) -> Self {
        let color = super::controls::parse_rgb(value("color").trim()).unwrap_or(DEFAULT_COLOR);
        let opacity = parse_opacity(value("opacity").trim()).unwrap_or(1.0);
        Self {
            color: Rgba {
                a: color.a * opacity,
                ..color
            },
            slant: FontStyle::parse_css(value("font-style").trim()),
            weight: FontWeight::parse_css(value("font-weight").trim()),
        }
    }
}

/// A CSS `opacity`: a number or a percentage, clamped to 0..=1.
fn parse_opacity(value: &str) -> Option<f32> {
    let number = match value.strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f32>().ok()? / 100.0,
        None => value.parse::<f32>().ok()?,
    };
    number.is_finite().then(|| number.clamp(0.0, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(pairs: &[(&str, &str)]) -> Style {
        Style::read(&|property| {
            pairs
                .iter()
                .find(|(p, _)| *p == property)
                .map_or_default(|(_, v)| (*v).to_owned())
        })
    }

    #[test]
    fn an_unstyled_placeholder_is_chrome_grey_upright_and_normal_weight() {
        assert_eq!(
            style(&[]),
            Style {
                color: DEFAULT_COLOR,
                slant: None,
                weight: None
            }
        );
    }

    #[test]
    fn placeholder_rules_set_colour_opacity_style_and_weight() {
        let got = style(&[
            ("color", " rgb(255, 0, 0)"),
            ("opacity", " 50%"),
            ("font-style", " italic"),
            ("font-weight", " 700"),
        ]);
        assert_eq!(got.color, Rgba::srgb(1.0, 0.0, 0.0, 0.5));
        assert_eq!(got.slant, Some(FontStyle::Italic));
        assert_eq!(got.weight, Some(FontWeight::BOLD));
    }

    #[test]
    fn opacity_is_a_clamped_number_or_percentage() {
        assert_eq!(parse_opacity("0.25"), Some(0.25));
        assert_eq!(parse_opacity("40%"), Some(0.4));
        assert_eq!(parse_opacity("3"), Some(1.0));
        assert_eq!(parse_opacity("-1"), Some(0.0));
        assert_eq!(parse_opacity("NaN"), None);
        assert_eq!(parse_opacity("half"), None);
    }
}
