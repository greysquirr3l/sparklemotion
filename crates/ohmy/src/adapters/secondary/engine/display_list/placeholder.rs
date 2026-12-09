//! The `placeholder` of an empty text field.
//!
//! Blitz lays out a field's value with a Parley editor and draws nothing for its
//! `placeholder`, and it never computes `::placeholder` styles. The builder lays the
//! placeholder out with a copy of the field's own editor, so it has the field's font, size,
//! line height and width, and paints it where the value would be, in the placeholder colour:
//! an author `::placeholder { color }` that the CSS shim moved to `--ohmy-placeholder-color`,
//! else Chrome's `#757575`.
//!
//! The layout needs a font context, and Blitz keeps its own private. The builder uses one of
//! ohmy's, made once per document with the same deterministic font setup (`engine/fonts.rs`),
//! and registers in it the TrueType and OpenType files the resource provider served, so a
//! placeholder in an `@font-face` font finds it. Those are known by the family in their own
//! name table: a font the `@font-face` rule renames, or one served as WOFF, falls back. A
//! placeholder that is only white space draws nothing, as in Chrome.

use std::sync::Mutex;

use blitz_dom::Node;
use blitz_dom::node::{TextBrush, TextInputData};
use parley::{FontContext, LayoutContext};

use super::Ctx;
use super::text;
use crate::adapters::secondary::css_shim::PLACEHOLDER_COLOR_PROPERTY;
use crate::domain::color::Rgba;
use crate::domain::geometry::Point;
use crate::domain::item::DisplayItem;

/// The font and layout contexts placeholders are laid out with.
pub(in crate::adapters::secondary::engine) struct Contexts {
    font: FontContext,
    layout: LayoutContext<TextBrush>,
    /// How many of the served fonts are registered with `font`.
    registered: usize,
}

/// A document's placeholder contexts, made on first use.
pub(in crate::adapters::secondary::engine) type Shared = Mutex<Option<Contexts>>;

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
    let mut editor = (*input.editor).clone();
    editor.set_text(&text);
    let Ok(mut shared) = ctx.placeholders.lock() else {
        return false;
    };
    let contexts = shared.get_or_insert_with(|| Contexts {
        font: super::super::fonts::font_context(),
        layout: LayoutContext::new(),
        registered: 0,
    });
    register_served_fonts(ctx, contexts);
    let layout = editor
        .layout(&mut contexts.font, &mut contexts.layout)
        .clone();
    drop(shared);
    let color = placeholder_color(ctx, node);
    let start = ctx.items.len();
    // The runs belong to the field; their colour is the placeholder's.
    let _clip_runs = text::emit_layout(ctx, &layout, node.id, origin);
    for item in ctx.items.get_mut(start..).unwrap_or_default() {
        if let DisplayItem::GlyphRun(run) = item {
            run.color = color;
        }
    }
    true
}

/// Registers the fonts served to the document since the last call, so a placeholder set in a
/// `@font-face` font finds it. They are known by the family their own name table gives.
fn register_served_fonts(ctx: &Ctx<'_>, contexts: &mut Contexts) {
    let served = ctx
        .served_fonts
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for bytes in served.iter().skip(contexts.registered) {
        let blob = parley::fontique::Blob::new(std::sync::Arc::clone(bytes) as _);
        contexts.font.collection.register_fonts(blob, None);
    }
    contexts.registered = served.len();
}

/// The author's placeholder colour, else Chrome's.
fn placeholder_color(ctx: &Ctx<'_>, node: &Node) -> Rgba {
    if node.primary_styles().is_none() {
        return DEFAULT_COLOR;
    }
    let value = ctx
        .doc
        .resolved_style_value(node.id, PLACEHOLDER_COLOR_PROPERTY);
    super::controls::parse_rgb(value.trim()).unwrap_or(DEFAULT_COLOR)
}
