//! The open `<select>` menu or input suggestions, drawn by GPUI over everything else below
//! their element, and the keys that work them.

use gpui::{
    App, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _,
    Pixels, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window, anchored, deferred,
    div, point, px, rgb,
};

use super::HtmlDocument;
use super::events;
use super::keys::{Activate, MenuChoose, MenuClose, MenuNext, MenuPrevious, Newline};
use super::model::{DocumentModel, Menu};

/// The tallest a menu grows before it scrolls, in pixels: about twenty options.
const MAX_HEIGHT: f32 = 480.0;

/// The menu for `menu`, anchored below its select in a document painted at `origin`.
pub(super) fn overlay(
    menu: &Menu,
    scroll: &ScrollHandle,
    origin: gpui::Point<Pixels>,
    model: &Entity<DocumentModel>,
) -> impl IntoElement {
    let below = point(
        origin.x + px(menu.anchor.origin.x.0),
        origin.y + px(menu.anchor.bottom().0),
    );
    let closer = model.clone();
    let mut list = div()
        .id("sparklemotion-select-menu")
        .occlude()
        .max_h(px(MAX_HEIGHT))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .min_w(px(menu.anchor.size.width.0))
        .py(px(4.0))
        .bg(rgb(0x00ff_ffff))
        .border_1()
        .border_color(rgb(0x00aa_aaaa))
        .rounded(px(6.0))
        .shadow_md()
        .on_mouse_down_out(move |_, _: &mut Window, cx: &mut App| {
            closer.update(cx, DocumentModel::close_menu);
        });
    for (index, option) in menu.options.iter().enumerate() {
        let chooser = model.clone();
        let selected = menu.selected == Some(index);
        let active = menu.active == Some(index);
        let row = div()
            .id(("sparklemotion-select-option", index))
            .px(px(10.0))
            .py(px(3.0))
            .when_else(
                option.disabled,
                |row| row.text_color(rgb(0x00aa_aaaa)),
                |row| row.hover(|style| style.bg(rgb(0x00e8_f0fe))),
            )
            .when_else(selected, |row| row.bg(rgb(0x00d2_e3fc)), |row| row)
            .when_else(active, |row| row.bg(rgb(0x00e8_f0fe)), |row| row)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                cx.stop_propagation();
                let deliveries = chooser.update(cx, |model, cx| model.choose(index, cx));
                events::deliver(deliveries, window, cx);
            })
            .child(option.label.clone());
        list = list.child(row);
    }
    deferred(
        anchored()
            .position(below)
            .snap_to_window_with_margin(px(8.0))
            .child(list),
    )
    .with_priority(1)
}

/// `if`/`else` on a builder.
trait WhenElse: Sized {
    fn when_else(
        self,
        cond: bool,
        yes: impl FnOnce(Self) -> Self,
        no: impl FnOnce(Self) -> Self,
    ) -> Self {
        if cond { yes(self) } else { no(self) }
    }
}

impl<T: Sized> WhenElse for T {}

impl HtmlDocument {
    pub(super) fn on_menu_next(
        &mut self,
        _: &MenuNext,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.model
            .update(cx, |model, cx| model.move_active(true, cx));
    }

    pub(super) fn on_menu_previous(
        &mut self,
        _: &MenuPrevious,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.model
            .update(cx, |model, cx| model.move_active(false, cx));
    }

    /// Enter chooses the option moved to. With none, the menu closes and Enter does what it
    /// would have: submits a field's form, or activates the focused element.
    pub(super) fn on_menu_choose(
        &mut self,
        _: &MenuChoose,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(deliveries) = self.model.update(cx, DocumentModel::choose_active) {
            events::deliver(deliveries, window, cx);
            return;
        }
        self.model.update(cx, DocumentModel::close_menu);
        if self.model.read(cx).focused_field().is_some() {
            self.on_newline(&Newline, window, cx);
        } else {
            self.on_activate(&Activate, window, cx);
        }
    }

    pub(super) fn on_menu_close(
        &mut self,
        _: &MenuClose,
        _: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.model.update(cx, DocumentModel::close_menu);
    }
}
