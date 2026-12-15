//! An element wrapper that gives its content a structural identity.

use gpui::{
    A11ySubtreeBuilder, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Window,
};

/// Wraps an element so GPUI sees `key` as its [`Element::id`].
///
/// The identity scopes element state: two siblings with different keys never
/// share state, and one element keeps its state when its siblings reorder. It
/// is structural only. The wrapper adds no hitbox, no focus handle and no
/// listeners, and it paints exactly what the wrapped element paints.
///
/// Build one with [`keyed`](super::keyed) or [`scoped`](super::scoped).
///
/// ```
/// use gpui::{Element, ElementId, div};
/// use sparklemotion::adapters::primary::html::NamespaceElement;
///
/// let element = NamespaceElement::new(ElementId::Integer(7), div());
/// assert_eq!(element.id(), Some(ElementId::Integer(7)));
/// ```
#[derive(Debug)]
pub struct NamespaceElement<E> {
    key: ElementId,
    inner: E,
}

impl<E: Element> NamespaceElement<E> {
    /// Wraps `inner` under `key`.
    pub const fn new(key: ElementId, inner: E) -> Self {
        Self { key, inner }
    }
}

impl<E: Element> Element for NamespaceElement<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(self.key.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector_id, bounds, request_layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }

    fn a11y_role(&self) -> Option<gpui::accesskit::Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder<'_>,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}
