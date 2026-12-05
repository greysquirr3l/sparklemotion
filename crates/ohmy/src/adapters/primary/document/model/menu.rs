//! `<select>`: its label, and the menu of options the view shows over the document.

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
    /// It cannot be chosen.
    pub disabled: bool,
}

/// The open menu of a `<select>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// The `<select>`.
    pub select: NodeId,
    /// Its border box in document CSS pixels, to anchor the menu below.
    pub anchor: Rect,
    /// The options, in order.
    pub options: Vec<MenuOption>,
    /// The index of the selected option.
    pub selected: Option<usize>,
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
            .map(|node| MenuOption {
                node,
                label: engine
                    .attribute(node, "label")
                    .ok()
                    .flatten()
                    .or_else(|| engine.text_content(node).ok())
                    .unwrap_or_default()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                disabled: super::super::events::chain(engine, node)
                    .into_iter()
                    .take_while(|a| *a != select)
                    .any(|a| engine.attribute(a, "disabled").ok().flatten().is_some()),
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

    /// Keeps each `<select>`'s `data-ohmy-label` on its selected option's text, which the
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
                .attribute(select, "data-ohmy-label")
                .ok()
                .flatten();
            if current.as_deref() != Some(label.as_str())
                && let Err(error) = self.engine.set_attribute(select, "data-ohmy-label", &label)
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
            select,
            anchor,
            options,
            selected,
        });
        cx.notify();
        true
    }

    /// The open menu.
    pub(in crate::adapters::primary::document) const fn menu(&self) -> Option<&Menu> {
        self.menu.as_ref()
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

    /// Chooses option `index` of the open menu: it becomes the selected option, the menu
    /// closes, and `input` and `change` fire when the choice changed.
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
