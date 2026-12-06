//! Selecting text with the pointer and reading it back for the clipboard.

use gpui::Context;

use crate::domain::geometry::Point;

use super::DocumentModel;

/// Elements a press does not start a text selection in: they have their own press behaviour.
const NO_SELECTION: &str = "button, input, select, textarea, a[href], [draggable=true]";

impl DocumentModel {
    /// A primary press at `point`: starts a selection at the text there, or clears the
    /// selection when the press is on a control, a link or nothing selectable.
    pub(in crate::adapters::primary::document) fn select_from(
        &mut self,
        point: Point,
        cx: &mut Context<'_, Self>,
    ) {
        let on_control = self
            .hit(point)
            .is_some_and(|hit| self.engine.matches(hit, NO_SELECTION).unwrap_or(false));
        let had = self.engine.selected_text().is_some();
        if on_control {
            if had {
                let result = self.edit(
                    cx,
                    crate::adapters::secondary::engine::EngineDocument::clear_selection,
                );
                Self::report(result, cx);
            }
            return;
        }
        let result = self.edit(cx, |engine| engine.select_from(point).map(drop));
        Self::report(result, cx);
    }

    /// The pointer moved to `point` with the primary button held: the selection follows.
    pub(in crate::adapters::primary::document) fn select_to(
        &mut self,
        point: Point,
        cx: &mut Context<'_, Self>,
    ) {
        if self.field_drag(point, cx) {
            return;
        }
        if let Some(slider) = self.pointer.sliding {
            self.slide(slider, point, cx);
            return;
        }
        // A changed selection needs a new display list; an unchanged one costs nothing.
        let before = self.engine.selected_text();
        match self.engine.select_to(point) {
            Ok(true) if self.engine.selected_text() != before => {
                self.edit(cx, |_| ());
            }
            Ok(_) => {}
            Err(error) => Self::report(Err(error), cx),
        }
    }

    /// The selected text.
    pub(in crate::adapters::primary::document) fn selected_text(&self) -> Option<String> {
        self.engine.selected_text()
    }
}
