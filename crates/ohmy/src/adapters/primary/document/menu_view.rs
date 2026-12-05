//! The open `<select>` menu, drawn by GPUI over everything else, below its select.

use gpui::{
    App, Entity, InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels,
    Styled as _, Window, anchored, deferred, div, point, px, rgb,
};

use super::events;
use super::model::{DocumentModel, Menu};

/// The menu for `menu`, anchored below its select in a document painted at `origin`.
pub(super) fn overlay(
    menu: &Menu,
    origin: gpui::Point<Pixels>,
    model: &Entity<DocumentModel>,
) -> impl IntoElement {
    let below = point(
        origin.x + px(menu.anchor.origin.x.0),
        origin.y + px(menu.anchor.bottom().0),
    );
    let closer = model.clone();
    let mut list = div()
        .id("ohmy-select-menu")
        .occlude()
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
        let row = div()
            .id(("ohmy-select-option", index))
            .px(px(10.0))
            .py(px(3.0))
            .when_else(
                option.disabled,
                |row| row.text_color(rgb(0x00aa_aaaa)),
                |row| row.hover(|style| style.bg(rgb(0x00e8_f0fe))),
            )
            .when_else(selected, |row| row.bg(rgb(0x00d2_e3fc)), |row| row)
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
