//! Mounting native GPUI views in a document's `<gpui-view>` slots.

use gpui::{AnyView, Context, Pixels, Size};

use crate::adapters::secondary::engine::EngineError;
use crate::domain::slot::{InvalidSlotName, SlotName};

use super::HtmlDocument;

/// Why a view could not be mounted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MountError {
    /// The slot name breaks the rules of [`SlotName`].
    #[error(transparent)]
    Name(#[from] InvalidSlotName),
    /// The engine refused the size (a document limit).
    #[error(transparent)]
    Engine(#[from] EngineError),
}

impl HtmlDocument {
    /// Mounts `view` in the `<gpui-view name="..">` slot named `name`, replacing the view
    /// mounted there before. The view paints in the slot's CSS box, at its place in the
    /// document's paint order, and gets clicks and focus there; the box is sized by CSS. A name
    /// no `<gpui-view>` uses yet waits for one.
    ///
    /// The slot takes no size of its own: a size a view reported earlier is cleared, so the box
    /// is only as big as CSS makes it.
    ///
    /// ```no_run
    /// use gpui::{AppContext as _, Context, IntoElement, Render, Window, div};
    /// use sparklemotion::adapters::primary::document::HtmlDocument;
    ///
    /// struct Editor;
    ///
    /// impl Render for Editor {
    ///     fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
    ///         div()
    ///     }
    /// }
    ///
    /// # fn open(cx: &mut gpui::App) -> Result<(), Box<dyn std::error::Error>> {
    /// let page = HtmlDocument::new(
    ///     "<main style='display:grid;grid-template-columns:200px 1fr;height:100vh'>\
    ///      <nav>Files</nav><gpui-view name=editor></gpui-view></main>",
    ///     "",
    ///     cx,
    /// )?;
    /// let page = cx.new(|_| page);
    /// let editor = cx.new(|_| Editor);
    /// page.update(cx, |page, cx| page.mount("editor", editor, cx))?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`MountError::Name`] for a name that is not 1 to 128 ASCII letters, digits, `-`,
    /// `_`, `.` or `:`.
    pub fn mount(
        &mut self,
        name: &str,
        view: impl Into<AnyView>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), MountError> {
        let name = SlotName::new(name)?;
        let view = view.into();
        self.handle()
            .update(cx, |doc| doc.set_slot_size(&name, None))?;
        self.model
            .update(cx, |model, _| model.mount_view(name, view));
        cx.notify();
        Ok(())
    }

    /// [`mount`](Self::mount), with the size the slot takes when CSS does not size it, as an
    /// image's natural size would be. Author CSS that sizes the box still wins.
    ///
    /// # Errors
    ///
    /// Returns [`MountError::Name`] for an invalid name and [`MountError::Engine`] when the
    /// engine refuses the size.
    pub fn mount_with_size(
        &mut self,
        name: &str,
        view: impl Into<AnyView>,
        size: Size<Pixels>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), MountError> {
        let slot = SlotName::new(name)?;
        let natural = (f32::from(size.width), f32::from(size.height));
        self.mount(name, view, cx)?;
        self.handle()
            .update(cx, |doc| doc.set_slot_size(&slot, Some(natural)))?;
        Ok(())
    }

    /// Takes the view out of the slot named `name` and returns it. The slot keeps its box and
    /// paints nothing; a size given with [`mount_with_size`](Self::mount_with_size) is cleared.
    ///
    /// # Errors
    ///
    /// Returns [`MountError::Name`] for an invalid name and [`MountError::Engine`] when the
    /// engine refuses the change.
    pub fn unmount(
        &mut self,
        name: &str,
        cx: &mut Context<'_, Self>,
    ) -> Result<Option<AnyView>, MountError> {
        let slot = SlotName::new(name)?;
        self.handle()
            .update(cx, |doc| doc.set_slot_size(&slot, None))?;
        let view = self.model.update(cx, |model, _| model.unmount_view(&slot));
        cx.notify();
        Ok(view)
    }
}
