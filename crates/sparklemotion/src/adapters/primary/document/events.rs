//! Typed DOM events and the handlers registered for them by selector.

use std::rc::Rc;

use gpui::{App, Window};

use crate::adapters::secondary::engine::EngineDocument;
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;

/// What happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomEventKind {
    /// A primary button press and release on the same element (or the nearest element that
    /// holds both).
    Click,
    /// A form was submitted: a submit button inside it was clicked, or Enter pressed in one of
    /// its fields. Carries the named values of its controls, in tree order. An invalid control
    /// blocks submission.
    Submit {
        /// `(name, value)` pairs, as a form would send them.
        values: Vec<(String, String)>,
    },
    /// A form control's value changed as the user typed. Fired by the form controls (T13).
    Input,
    /// A form control's value was committed. Fired by the form controls (T13).
    Change,
    /// A drag started on a `draggable=true` element.
    DragStart,
    /// A drag moved over the element (once each time it enters a new element).
    DragOver,
    /// Something was dropped on the element: dragged elements, text, or files from the system.
    Drop {
        /// Paths of files dropped from the system, empty for a drag inside the document.
        paths: Vec<std::path::PathBuf>,
        /// The element that was dragged, for a drag inside the document.
        dragged: Option<NodeId>,
    },
    /// A link was clicked. The document never follows a link itself: the event carries the
    /// `href`, so the application can decide where to go, and can refuse to go anywhere.
    Navigate {
        /// The `href` of the link, as it is written.
        href: String,
    },
}

impl DomEventKind {
    /// True when `self` and `other` are the same kind, whatever they carry.
    fn same_kind(&self, other: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(other)
    }
}

/// An event delivered to a handler.
#[derive(Debug, Clone, PartialEq)]
pub struct DomEvent {
    /// What happened.
    pub kind: DomEventKind,
    /// The element it happened to.
    pub target: NodeId,
    /// The element the handler's selector matched: the target or one of its ancestors.
    pub current_target: NodeId,
    /// Where the pointer was, in document CSS pixels, when there was one.
    pub position: Option<Point>,
}

/// A handler for events of one kind.
pub(super) type Handler = Rc<dyn Fn(&DomEvent, &mut Window, &mut App)>;

/// Handlers by event kind and selector, in the order they were added.
#[derive(Default)]
pub(super) struct Handlers {
    list: Vec<(DomEventKind, String, Handler)>,
    /// Handlers on one element each, from a template; replaced as a whole when it patches.
    by_node: Vec<(DomEventKind, NodeId, Handler)>,
}

/// The longest ancestor chain followed; a deeper document is refused by the engine anyway.
const MAX_CHAIN: usize = 4096;

/// `node` and its ancestor elements, innermost first.
pub(super) fn chain(engine: &EngineDocument, node: NodeId) -> Vec<NodeId> {
    let mut out = vec![node];
    let mut current = node;
    while let Some(parent) = engine.parent_element(current) {
        if out.len() >= MAX_CHAIN {
            break;
        }
        out.push(parent);
        current = parent;
    }
    out
}

/// The `href` of the nearest `<a href>` around `node`: what a click there navigates to.
///
/// `None` when the click did not land on a link.
pub(super) fn link_around(engine: &EngineDocument, node: NodeId) -> Option<String> {
    chain(engine, node)
        .into_iter()
        .find(|n| engine.matches(*n, "a[href]").unwrap_or(false))
        .and_then(|n| engine.attribute(n, "href").ok().flatten())
}

impl Handlers {
    pub(super) fn add(&mut self, kind: DomEventKind, selector: String, handler: Handler) {
        self.list.push((kind, selector, handler));
    }

    /// Replaces the handlers that sit on single elements.
    pub(super) fn set_node_handlers(&mut self, handlers: Vec<(DomEventKind, NodeId, Handler)>) {
        self.by_node = handlers;
    }

    /// The events to deliver for `kind` at `target`: one per handler whose selector matches
    /// the target or an ancestor, innermost first (the way the event bubbles).
    pub(super) fn deliveries(
        &self,
        engine: &EngineDocument,
        kind: &DomEventKind,
        target: NodeId,
        position: Option<Point>,
    ) -> Vec<(Handler, DomEvent)> {
        let mut out = Vec::new();
        let listened = self.list.iter().any(|(k, _, _)| k.same_kind(kind))
            || self.by_node.iter().any(|(k, _, _)| k.same_kind(kind));
        if !listened {
            return out;
        }
        for current in chain(engine, target) {
            for (k, selector, handler) in &self.list {
                if k.same_kind(kind) && engine.matches(current, selector).unwrap_or(false) {
                    out.push((
                        Rc::clone(handler),
                        DomEvent {
                            kind: kind.clone(),
                            target,
                            current_target: current,
                            position,
                        },
                    ));
                }
            }
            for (k, node, handler) in &self.by_node {
                if k.same_kind(kind) && *node == current {
                    out.push((
                        Rc::clone(handler),
                        DomEvent {
                            kind: kind.clone(),
                            target,
                            current_target: current,
                            position,
                        },
                    ));
                }
            }
        }
        out
    }
}

/// Calls each handler with its event.
pub(super) fn deliver(deliveries: Vec<(Handler, DomEvent)>, window: &mut Window, cx: &mut App) {
    for (handler, event) in deliveries {
        handler(&event, window, cx);
    }
}
