//! A GPUI element that paints a display list.
//!
//! The document view (T11) builds one of these every frame from the list it holds; the
//! [`Painter`] it shares survives between frames, so unchanged content costs no new resources.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Style, Window, relative,
};

use crate::domain::display_list::DisplayList;
use crate::domain::resources::ResourceTable;

use super::painter::Painter;

/// Paints a display list into the bounds GPUI lays it out at, filling its parent, with the
/// document origin at the element's top-left corner and nothing drawn outside it.
#[derive(Debug, Clone)]
pub struct DisplayListElement {
    list: Arc<DisplayList>,
    resources: Arc<ResourceTable>,
    painter: Rc<RefCell<Painter>>,
}

impl DisplayListElement {
    /// An element that paints `list` with `painter`. Keep the painter between frames.
    ///
    /// ```
    /// use std::{cell::RefCell, rc::Rc, sync::Arc};
    /// use sparklemotion::adapters::primary::paint::{DisplayListElement, Painter};
    /// use sparklemotion::domain::display_list::DisplayList;
    /// use sparklemotion::domain::resources::ResourceTable;
    ///
    /// let painter = Rc::new(RefCell::new(Painter::new()));
    /// let element = DisplayListElement::new(
    ///     Arc::new(DisplayList::default()),
    ///     Arc::new(ResourceTable::new()),
    ///     Rc::clone(&painter),
    /// );
    /// # drop(element);
    /// ```
    #[must_use]
    pub const fn new(
        list: Arc<DisplayList>,
        resources: Arc<ResourceTable>,
        painter: Rc<RefCell<Painter>>,
    ) -> Self {
        Self {
            list,
            resources,
            painter,
        }
    }
}

impl Element for DisplayListElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        // A painter shared by two elements painting in the same frame would be borrowed twice;
        // the second element then draws nothing rather than panicking.
        let Ok(mut painter) = self.painter.try_borrow_mut() else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            painter.paint(window, bounds.origin, &self.list, &self.resources);
        });
    }
}
