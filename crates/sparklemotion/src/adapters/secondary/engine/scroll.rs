//! Programmatic scrolling of scroll containers and of the document.
//!
//! A scroll changes a scroll offset and nothing else: the next display list carries it in the
//! scroll frame of the container, and its items are the same as before.

use crate::domain::geometry::{Point, Px};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;

/// A finite offset in CSS pixels as Blitz's type; NaN and infinities become 0.
fn offset(to: Point) -> (f64, f64) {
    let finite = |v: f32| if v.is_finite() { f64::from(v) } else { 0.0 };
    (finite(to.x.0), finite(to.y.0))
}

#[expect(clippy::cast_possible_truncation, reason = "scroll offsets fit f32")]
const fn domain(p: blitz_dom::Point<f64>) -> Point {
    Point::new(Px(p.x as f32), Px(p.y as f32))
}

impl EngineDocument {
    /// Scrolls the element to `to`, in CSS pixels from the start of its content, clamped to its
    /// scroll range, and returns the offset it ended at. An element that does not scroll stays
    /// at zero.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    /// use sparklemotion::domain::geometry::{Point, Px};
    ///
    /// let mut doc = EngineDocument::from_html(
    ///     "<div id=s style='height:50px;overflow:auto'><div style='height:200px'></div></div>",
    ///     EngineOptions::default(),
    /// )
    /// .expect("parses");
    /// doc.resolve(0.0).expect("resolves");
    /// let s = doc.element_by_id("s").expect("exists");
    /// let at = doc.scroll_to(s, Point::new(Px(0.0), Px(500.0))).expect("scrolls");
    /// assert_eq!(at.y, Px(150.0));
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], and the errors of
    /// a document whose engine panicked.
    pub fn scroll_to(&mut self, node: NodeId, to: Point) -> Result<Point, EngineError> {
        self.element(node)?;
        let (x, y) = offset(to);
        let id = blitz_id(node);
        self.guard_mut("scroll_to", |doc| {
            doc.scroll_to(id, x, y, blitz_dom::ScrollBehavior::Instant);
            doc.get_node(id)
                .map_or_else(Point::default, |n| domain(*n.scroll_offset()))
        })
    }

    /// Scrolls the document to `to` and returns where it ended. Negative offsets become 0; the
    /// caller clamps to the end of the content (the display list's scroll frame knows it).
    ///
    /// # Errors
    ///
    /// Returns the errors of a document whose engine panicked.
    pub fn scroll_viewport_to(&mut self, to: Point) -> Result<Point, EngineError> {
        let (x, y) = offset(to);
        self.guard_mut("scroll_viewport_to", |doc| {
            doc.set_viewport_scroll(blitz_dom::Point {
                x: x.max(0.0),
                y: y.max(0.0),
            });
            domain(doc.viewport_scroll())
        })
    }

    /// How far the document is scrolled.
    #[must_use]
    pub fn viewport_scroll(&self) -> Point {
        domain(self.doc.viewport_scroll())
    }
}
