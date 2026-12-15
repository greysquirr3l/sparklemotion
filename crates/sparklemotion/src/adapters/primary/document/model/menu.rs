//! `<select>`: its label, and the menu of options the view shows over the document. The same
//! menu shows an input's `<datalist>` suggestions (see `suggest`).

use gpui::Context;

use crate::domain::geometry::Rect;
use crate::domain::ids::NodeId;

use super::super::events::{DomEvent, DomEventKind, Handler};
use super::DocumentModel;

/// One option in an open menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuOption {
    /// The `<option>`.
    pub node: NodeId,
    /// Its text.
    pub label: String,
    /// The value choosing it gives: the `<option>`'s `value`, or its text.
    pub value: String,
    /// It cannot be chosen.
    pub disabled: bool,
}

/// What an open menu chooses for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuKind {
    /// The options of a `<select>`.
    Select,
    /// The `<datalist>` suggestions of a text input, filtered by what has been typed.
    Suggestions,
}

/// The open menu of a `<select>`, or of an input's suggestions.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// What it chooses for.
    pub kind: MenuKind,
    /// The `<select>`, or the input.
    pub select: NodeId,
    /// Its border box in document CSS pixels, to anchor the menu below.
    pub anchor: Rect,
    /// The options, in order.
    pub options: Vec<MenuOption>,
    /// The index of the selected option.
    pub selected: Option<usize>,
    /// The option the arrow keys have moved to, which Enter chooses.
    pub active: Option<usize>,
}

impl DocumentModel {
    /// The options of a `<select>`, and which is selected: the last with `selected`, or the
    /// first that is not disabled.
    fn options(&self, select: NodeId) -> (Vec<MenuOption>, Option<usize>) {
        let engine = &self.engine;
        let nodes = engine
            .query_selector_all("option")
            .unwrap_or_default()
            .into_iter()
            .filter(|o| {
                super::super::events::chain(engine, *o)
                    .into_iter()
                    .skip(1)
                    .any(|a| a == select)
            });
        let options: Vec<MenuOption> = nodes
            .map(|node| {
                let text = engine
                    .text_content(node)
                    .ok()
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                MenuOption {
                    node,
                    label: engine.attribute(node, "label").ok().flatten().map_or_else(
                        || text.clone(),
                        |l| l.split_whitespace().collect::<Vec<_>>().join(" "),
                    ),
                    value: engine
                        .attribute(node, "value")
                        .ok()
                        .flatten()
                        .unwrap_or(text),
                    disabled: super::super::events::chain(engine, node)
                        .into_iter()
                        .take_while(|a| *a != select)
                        .any(|a| engine.attribute(a, "disabled").ok().flatten().is_some()),
                }
            })
            .collect();
        let selected = options
            .iter()
            .rposition(|o| {
                engine
                    .attribute(o.node, "selected")
                    .ok()
                    .flatten()
                    .is_some()
            })
            .or_else(|| options.iter().position(|o| !o.disabled));
        (options, selected)
    }

    /// Keeps each `<select>`'s `data-sparklemotion-label` on its selected option's text, which the
    /// user-agent sheet shows. Runs when the document changed, not on idle frames.
    pub(super) fn sync_select_labels(&mut self) {
        if self.labels_synced == Some(self.revision) {
            return;
        }
        self.labels_synced = Some(self.revision);
        for select in self.engine.query_selector_all("select").unwrap_or_default() {
            let (options, selected) = self.options(select);
            let label = selected
                .and_then(|i| options.get(i))
                .map_or("", |o| o.label.as_str())
                .to_owned();
            let current = self
                .engine
                .attribute(select, "data-sparklemotion-label")
                .ok()
                .flatten();
            if current.as_deref() != Some(label.as_str())
                && let Err(error) =
                    self.engine
                        .set_attribute(select, "data-sparklemotion-label", &label)
            {
                self.failures.push(error.to_string());
            }
        }
    }

    /// Opens the menu of `select` when it is one and is enabled. Returns true when it opened.
    pub(super) fn open_menu(&mut self, select: NodeId, cx: &mut Context<'_, Self>) -> bool {
        let is_select = self
            .engine
            .matches(select, "select:enabled")
            .unwrap_or(false);
        let Ok(anchor) = self.engine.rect_of(select) else {
            return false;
        };
        if !is_select {
            return false;
        }
        let (options, selected) = self.options(select);
        self.menu = Some(Menu {
            kind: MenuKind::Select,
            select,
            anchor,
            options,
            selected,
            active: selected,
        });
        // A fresh handle, so a menu opens at the top with its selected option in view.
        self.menu_scroll = gpui::ScrollHandle::new();
        if let Some(selected) = selected {
            self.menu_scroll.scroll_to_item(selected);
        }
        cx.notify();
        true
    }

    /// Moves the open menu's active option to the next enabled one down or up.
    pub(in crate::adapters::primary::document) fn move_active(
        &mut self,
        down: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(menu) = self.menu.as_mut()
            && let Some(next) = next_enabled(&menu.options, menu.active, down)
        {
            menu.active = Some(next);
            self.menu_scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    /// Chooses the open menu's active option. `None` when there is none, so Enter does what it
    /// does without a menu.
    pub(in crate::adapters::primary::document) fn choose_active(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) -> Option<Vec<(Handler, DomEvent)>> {
        let active = self.menu.as_ref()?.active?;
        Some(self.choose(active, cx))
    }

    /// The open menu.
    pub(in crate::adapters::primary::document) const fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
    }

    /// The open menu's scroll position, which the view tracks.
    pub(in crate::adapters::primary::document) const fn menu_scroll(&self) -> &gpui::ScrollHandle {
        &self.menu_scroll
    }

    /// Closes the menu without choosing.
    pub(in crate::adapters::primary::document) fn close_menu(
        &mut self,
        cx: &mut Context<'_, Self>,
    ) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Chooses option `index` of the open menu, which closes. In a `<select>` it becomes the
    /// selected option and `input` and `change` fire when the choice changed; a suggestion's
    /// value goes into its input.
    pub(in crate::adapters::primary::document) fn choose(
        &mut self,
        index: usize,
        cx: &mut Context<'_, Self>,
    ) -> Vec<(Handler, DomEvent)> {
        let Some(menu) = self.menu.take() else {
            return Vec::new();
        };
        cx.notify();
        let Some(chosen) = menu.options.get(index).filter(|o| !o.disabled) else {
            return Vec::new();
        };
        if menu.kind == MenuKind::Suggestions {
            let value = chosen.value.clone();
            return self.take_suggestion(menu.select, value, cx);
        }
        if menu.selected == Some(index) {
            return Vec::new();
        }
        let others: Vec<NodeId> = menu.options.iter().map(|o| o.node).collect();
        let chosen = chosen.node;
        let result = self.edit(cx, |engine| {
            for option in &others {
                if *option != chosen {
                    engine.remove_attribute(*option, "selected")?;
                }
            }
            engine.set_attribute(chosen, "selected", "")
        });
        Self::report(result, cx);
        self.interacted(menu.select);
        let mut out =
            self.handlers
                .deliveries(&self.engine, &DomEventKind::Input, menu.select, None);
        out.extend(self.handlers.deliveries(
            &self.engine,
            &DomEventKind::Change,
            menu.select,
            None,
        ));
        out
    }
}

/// The next enabled option after `from` (down) or before it (up); from nothing, the first or
/// last. `None` at the end of the list.
fn next_enabled(options: &[MenuOption], from: Option<usize>, down: bool) -> Option<usize> {
    let enabled = |i: &usize| options.get(*i).is_some_and(|o| !o.disabled);
    match (from, down) {
        (None, true) => (0..options.len()).find(enabled),
        (None, false) => (0..options.len()).rev().find(enabled),
        (Some(i), true) => (i.saturating_add(1)..options.len()).find(enabled),
        (Some(i), false) => (0..i).rev().find(enabled),
    }
}

#[cfg(test)]
mod tests {
    use super::{MenuOption, next_enabled};
    use crate::domain::ids::NodeId;

    #[test]
    fn the_active_option_skips_disabled_ones_and_stops_at_the_ends() {
        let option = |disabled| MenuOption {
            node: NodeId(1),
            label: String::new(),
            value: String::new(),
            disabled,
        };
        let options = [option(true), option(false), option(true), option(false)];
        assert_eq!(next_enabled(&options, None, true), Some(1));
        assert_eq!(next_enabled(&options, None, false), Some(3));
        assert_eq!(next_enabled(&options, Some(1), true), Some(3));
        assert_eq!(next_enabled(&options, Some(3), true), None);
        assert_eq!(next_enabled(&options, Some(1), false), None);
        assert!(next_enabled(&[], None, true).is_none());
    }
}
