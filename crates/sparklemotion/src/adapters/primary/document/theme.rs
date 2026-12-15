//! A document following the app's [`Theme`]: its tokens as `--theme-*` custom properties on the
//! root element, rewritten when the theme changes.

use gpui::{App, Context};

use crate::adapters::primary::theme::ActiveTheme;
use crate::adapters::secondary::engine::EngineError;
use crate::domain::ids::NodeId;
use crate::domain::theme::Theme;

use super::{DocumentEvent, HtmlDocument};

impl HtmlDocument {
    /// Writes `theme`'s tokens as `--theme-*` custom properties on the root element, for the
    /// document's CSS to use with `var(--theme-surface)` and the like. Documents follow the
    /// app's theme ([`set_theme`](crate::adapters::primary::theme::set_theme)) by themselves;
    /// this is for a document that shows another one.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] for a document without a root element.
    pub fn apply_theme(&mut self, theme: &Theme, cx: &mut App) -> Result<(), EngineError> {
        if self.theme.as_ref() == Some(theme) {
            return Ok(());
        }
        self.handle().update(cx, |doc| {
            let root = doc.root().ok_or(EngineError::NodeNotFound(NodeId(0)))?;
            for (name, value) in theme.custom_properties() {
                doc.set_custom_property(root, name, &value)?;
            }
            Ok::<(), EngineError>(())
        })?;
        self.theme = Some(theme.clone());
        Ok(())
    }

    /// Applies the app's theme, when one was set.
    pub(super) fn follow_theme(&mut self, cx: &mut App) -> Result<(), EngineError> {
        let Some(active) = cx.try_global::<ActiveTheme>() else {
            return Ok(());
        };
        let theme = active.0.clone();
        self.apply_theme(&theme, cx)
    }

    /// [`follow_theme`](Self::follow_theme) from the view, reporting a failure as an event.
    pub(super) fn on_theme_changed(&mut self, cx: &mut Context<'_, Self>) {
        if let Err(error) = self.follow_theme(cx) {
            cx.emit(DocumentEvent::Failed(error.to_string()));
        }
    }
}
