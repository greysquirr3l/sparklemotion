//! `<datalist>` suggestions: while an input with a `list` has focus, the options that contain
//! the text typed so far show in the menu below it, and choosing one puts its value in the field.

use gpui::Context;

use crate::adapters::secondary::engine::TextEdit;
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler};
use super::DocumentModel;
use super::menu::{Menu, MenuKind, MenuOption};

/// Whether a suggestion goes with what has been typed: it contains it, ignoring case, and is
/// not exactly it. Everything goes with an empty field.
fn offered(value: &str, label: &str, typed: &str) -> bool {
    if typed.is_empty() {
        return true;
    }
    let lower = typed.to_lowercase();
    value != typed
        && (value.to_lowercase().contains(&lower) || label.to_lowercase().contains(&lower))
}

impl DocumentModel {
    /// Opens, refreshes, or closes the suggestion menu of `input` for its current value. An open
    /// `<select>` menu is left alone.
    pub(super) fn suggest(&mut self, input: NodeId, cx: &mut Context<'_, Self>) {
        if self
            .menu
            .as_ref()
            .is_some_and(|m| m.kind == MenuKind::Select)
        {
            return;
        }
        let typed = self.engine.control_value(input).unwrap_or_default();
        let options: Vec<MenuOption> = self
            .engine
            .datalist_options(input)
            .into_iter()
            .filter(|o| offered(&o.value, &o.label, &typed))
            .map(|o| MenuOption {
                node: o.node,
                label: o.label,
                value: o.value,
                disabled: false,
            })
            .collect();
        let next = self
            .engine
            .rect_of(input)
            .ok()
            .filter(|_| !options.is_empty())
            .map(|anchor| Menu {
                kind: MenuKind::Suggestions,
                select: input,
                anchor,
                options,
                selected: None,
                active: None,
            });
        if self.menu != next {
            self.menu_scroll = gpui::ScrollHandle::new();
            self.menu = next;
            cx.notify();
        }
    }

    /// Closes the suggestions unless they belong to `input`.
    pub(super) fn close_suggestions_except(&mut self, input: Option<NodeId>) {
        if self
            .menu
            .as_ref()
            .is_some_and(|m| m.kind == MenuKind::Suggestions && Some(m.select) != input)
        {
            self.menu = None;
        }
    }

    /// Puts a chosen suggestion in its input in place of the value, as typing would: `input`
    /// fires, and `change` follows when the field is left.
    pub(super) fn take_suggestion(
        &mut self,
        input: NodeId,
        value: String,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let result = self.edit(cx, |engine| {
            engine.edit_text(input, TextEdit::SelectAll)?;
            engine.edit_text(input, TextEdit::Insert(value))
        });
        match result {
            Ok(true) => self
                .handlers
                .deliveries(&self.engine, &DomEventKind::Input, input, None),
            Ok(false) => Vec::new(),
            Err(error) => {
                Self::report(Err(error), cx);
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::offered;

    #[test]
    fn suggestions_contain_the_typed_text_ignoring_case() {
        assert!(offered("Rust", "Rust", ""));
        assert!(offered("Rust", "Rust", "us"));
        assert!(offered("Rust", "Rust", "RU"));
        assert!(offered("r1", "Rust", "rus"), "the label counts too");
        assert!(
            !offered("Rust", "Rust", "Rust"),
            "an exact match is already typed"
        );
        assert!(!offered("Go", "Go", "rust"));
    }
}
