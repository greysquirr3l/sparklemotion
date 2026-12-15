//! Text selection: started and extended by the pointer, read back for copying.
//!
//! Blitz keeps the selection; the display list paints it (see `display_list/selection.rs`), so a
//! selection change needs a new display list but no new style or layout.

use crate::domain::geometry::Point;

use super::document::EngineDocument;
use super::error::EngineError;

impl EngineDocument {
    /// Starts a selection at the text under `point` (viewport CSS pixels). Returns false, and
    /// clears any selection, when there is no text there.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NeedsResolve`] when the tree changed since the last resolve, and
    /// the errors of a document whose engine panicked.
    pub fn select_from(&mut self, point: Point) -> Result<bool, EngineError> {
        self.check_layout_fresh("select_from")?;
        self.guard_mut("select_from", |doc| {
            if let Some((node, offset)) = doc.find_text_position(point.x.get(), point.y.get()) {
                doc.set_text_selection(node, offset, node, offset);
                true
            } else {
                doc.clear_text_selection();
                false
            }
        })
    }

    /// Moves the end of the selection to the text under `point`. Returns true when it moved.
    ///
    /// # Errors
    ///
    /// The same as [`select_from`](Self::select_from).
    pub fn select_to(&mut self, point: Point) -> Result<bool, EngineError> {
        self.check_layout_fresh("select_to")?;
        self.guard_mut("select_to", |doc| {
            doc.extend_text_selection_to_point(point.x.get(), point.y.get())
        })
    }

    /// Clears the selection.
    ///
    /// # Errors
    ///
    /// Returns the errors of a document whose engine panicked.
    pub fn clear_selection(&mut self) -> Result<(), EngineError> {
        self.guard_mut("clear_selection", |doc| doc.clear_text_selection())
    }

    /// The selected text, or `None` when nothing is selected.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    /// use sparklemotion::domain::geometry::{Point, Px};
    ///
    /// let mut doc = EngineDocument::from_html(
    ///     "<body style='margin:0;font:20px sans-serif'><p style='margin:0'>Hello world</p></body>",
    ///     EngineOptions::default(),
    /// )
    /// .expect("parses");
    /// doc.resolve(0.0).expect("resolves");
    /// doc.select_from(Point::new(Px(1.0), Px(10.0))).expect("selects");
    /// doc.select_to(Point::new(Px(400.0), Px(10.0))).expect("extends");
    /// assert_eq!(doc.selected_text().as_deref(), Some("Hello world"));
    /// # }
    /// ```
    #[must_use]
    pub fn selected_text(&self) -> Option<String> {
        self.guard("selected_text", |doc| doc.get_selected_text())
            .ok()
            .flatten()
    }
}
