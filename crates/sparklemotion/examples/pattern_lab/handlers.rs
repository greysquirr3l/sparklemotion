//! The Pattern Lab scripts, re-created as typed Rust handlers.
//!
//! Each script in the lab's pages becomes one function here, over the engine's own API. There
//! is no script engine and nothing is parsed at runtime: a handler takes the engine document
//! and the nodes it works on, so it can be tested without a window.
//!
//! The page's own CSS does the rest. The lab styles `.el.dimmed`, `.detail-panel.open` and
//! `.filter-btn.active`, so the handlers only move classes around and fill in text.

use gpui::App;
use sparklemotion::adapters::primary::document::DocumentHandle;
use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineError};
use sparklemotion::domain::ids::NodeId;

/// The class the stagger animation runs under.
const PLAYING: &str = "playing";
/// The class the detail panel is open under.
const OPEN: &str = "open";
/// The class the filter button is active under.
const ACTIVE: &str = "active";
/// The class an element outside the chosen category is dimmed under.
const DIMMED: &str = "dimmed";

/// The detail panel's fields: the id the page gives the field, and the data attribute it shows.
const PANEL_FIELDS: [(&str, &str); 9] = [
    ("d-num", "z"),
    ("d-sym", "sym"),
    ("d-name-hex", "name"),
    ("d-name", "name"),
    ("d-cat", "cat"),
    ("d-mass", "mass"),
    ("d-phase", "phase"),
    ("d-config", "config"),
    ("d-year", "year"),
];

/// The name each category has, as the page's script spells it.
const CATEGORY_NAMES: [(&str, &str); 11] = [
    ("alkali", "Alkali metal"),
    ("alkaline", "Alkaline earth metal"),
    ("transition", "Transition metal"),
    ("post", "Post-transition metal"),
    ("metalloid", "Metalloid"),
    ("nonmetal", "Reactive nonmetal"),
    ("halogen", "Halogen"),
    ("noble", "Noble gas"),
    ("lanthanide", "Lanthanide"),
    ("actinide", "Actinide"),
    ("unknown", "Unknown properties"),
];

/// The categories whose colour is dark enough to want white text on it.
const DARK_CATEGORIES: [&str; 4] = ["transition", "noble", "actinide", "unknown"];

/// The name of a category, or the category itself when the lab has no name for it.
#[must_use]
pub fn category_name(category: &str) -> &str {
    CATEGORY_NAMES
        .iter()
        .find(|(key, _)| *key == category)
        .map_or(category, |(_, name)| *name)
}

/// The stagger replay button: the class comes off the list, the styles are flushed, and the
/// class goes back on, so the animation runs again.
///
/// The flush is what the browser gets from reading `offsetWidth`: the style has to be
/// recalculated while the class is off, or the animation would carry on instead of starting
/// over.
///
/// # Errors
///
/// Returns the [`EngineError`] of the class change or of the flush.
pub fn replay_stagger(
    handle: &DocumentHandle,
    list: NodeId,
    cx: &mut App,
) -> Result<(), EngineError> {
    handle.restart_class(list, PLAYING, cx)
}

/// The popup toggle: the panel's `hidden` attribute comes and goes.
///
/// Returns whether the panel is hidden now.
///
/// # Errors
///
/// Returns the [`EngineError`] of the attribute change.
pub fn toggle_popup(engine: &mut EngineDocument, panel: NodeId) -> Result<bool, EngineError> {
    engine.toggle_attribute(panel, "hidden", None)
}

/// The range slider's readout: the value the slider holds becomes the readout's text.
///
/// # Errors
///
/// Returns the [`EngineError`] of the text change.
pub fn show_range_value(
    engine: &mut EngineDocument,
    slider: NodeId,
    readout: NodeId,
) -> Result<(), EngineError> {
    let value = engine.control_value(slider).unwrap_or_default();
    engine.set_text(readout, &value)
}

/// The colour picker's swatch: the colour becomes the swatch's background.
///
/// # Errors
///
/// Returns the [`EngineError`] of the style change.
pub fn show_colour(
    engine: &mut EngineDocument,
    picker: NodeId,
    swatch: NodeId,
) -> Result<(), EngineError> {
    let colour = engine.control_value(picker).unwrap_or_default();
    engine.set_style_property(swatch, "background", &colour)
}

/// The periodic table: the element's data fills the detail panel, and the panel opens.
///
/// # Errors
///
/// Returns the [`EngineError`] of reading the data or of filling the panel.
pub fn show_element(
    engine: &mut EngineDocument,
    element: NodeId,
    panel: NodeId,
) -> Result<(), EngineError> {
    let data = engine.dataset(element)?;
    for (field, key) in PANEL_FIELDS {
        let Some(node) = engine.query_selector(&format!("#{field}"))? else {
            continue;
        };
        let value = if field == "d-cat" {
            category_name(data.get(key).map_or("", String::as_str)).to_owned()
        } else {
            data.get(key).cloned().unwrap_or_default()
        };
        engine.set_text(node, &value)?;
    }
    // The swatch takes the category's colour, as the page's script does.
    if let Some(category) = data.get("cat") {
        paint_swatch(engine, category)?;
    }
    engine.add_class(panel, OPEN)?;
    Ok(())
}

/// The swatch takes the category's colour, as the page's script does.
///
/// The colour is a CSS variable, and an engine that refuses one leaves the swatch as the
/// page's CSS styled it.
///
/// # Errors
///
/// Returns the [`EngineError`] of the style change.
fn paint_swatch(engine: &mut EngineDocument, category: &str) -> Result<(), EngineError> {
    let Some(hex) = engine.query_selector("#d-hex")? else {
        return Ok(());
    };
    let _ = engine.set_style_property(hex, "background", &format!("var(--c-{category})"));
    let text = if DARK_CATEGORIES.contains(&category) {
        "#fff"
    } else {
        "#000"
    };
    let _ = engine.set_style_property(hex, "color", text);
    Ok(())
}

/// The filter buttons: the one that was clicked becomes the active one, and every element
/// outside the chosen category is dimmed.
///
/// # Errors
///
/// Returns the [`EngineError`] of a class change.
pub fn filter(
    engine: &mut EngineDocument,
    buttons: &[NodeId],
    elements: &[NodeId],
    clicked: NodeId,
    category: &str,
) -> Result<(), EngineError> {
    for button in buttons {
        if *button == clicked {
            engine.add_class(*button, ACTIVE)?;
        } else {
            engine.remove_class(*button, ACTIVE)?;
        }
    }
    for element in elements {
        let element_category = engine.data(*element, "cat")?.unwrap_or_default();
        if category != "all" && element_category != category {
            engine.add_class(*element, DIMMED)?;
        } else {
            engine.remove_class(*element, DIMMED)?;
        }
    }
    Ok(())
}

/// The detail panel closes.
///
/// # Errors
///
/// Returns the [`EngineError`] of the class change.
pub fn close_panel(engine: &mut EngineDocument, panel: NodeId) -> Result<(), EngineError> {
    engine.remove_class(panel, OPEN)
}

/// The Escape key closes the detail panel, and no other key does.
///
/// Returns whether the panel was closed.
///
/// # Errors
///
/// Returns the [`EngineError`] of the class change.
pub fn close_on_escape(
    engine: &mut EngineDocument,
    panel: NodeId,
    key: &str,
) -> Result<bool, EngineError> {
    if key != "escape" {
        return Ok(false);
    }
    engine.remove_class(panel, OPEN)?;
    Ok(true)
}
