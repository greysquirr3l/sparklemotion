//! Reading the document: selectors, hit testing, layout boxes, and computed style.

use blitz_dom::Node;

use crate::domain::geometry::{Point, Rect};
use crate::domain::ids::NodeId;
use crate::domain::layout_snapshot::{LayoutSnapshot, NodeBox};
use crate::domain::transform::Affine2;

use super::document::EngineDocument;
use super::error::EngineError;

pub(super) fn blitz_id(id: NodeId) -> blitz_dom::NodeId {
    blitz_dom::NodeId::from_u64(id.0)
}

pub(super) fn domain_id(id: blitz_dom::NodeId) -> NodeId {
    NodeId(id.as_u64())
}

impl EngineDocument {
    /// The node, or [`EngineError::NodeNotFound`] for an id that is stale or foreign.
    pub(super) fn node(&self, id: NodeId) -> Result<&Node, EngineError> {
        self.doc
            .get_node(blitz_id(id))
            .ok_or(EngineError::NodeNotFound(id))
    }

    /// The node, which must be an element.
    pub(super) fn element(&self, id: NodeId) -> Result<&Node, EngineError> {
        let node = self.node(id)?;
        if node.is_element() {
            Ok(node)
        } else {
            Err(EngineError::NotAnElement(id))
        }
    }

    /// The first element matching a selector, in document order.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn query_selector(&self, selector: &str) -> Result<Option<NodeId>, EngineError> {
        self.doc
            .query_selector(selector)
            .map(|found| found.map(domain_id))
            .map_err(|_| invalid(selector))
    }

    /// Every element matching a selector, in document order.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse.
    pub fn query_selector_all(&self, selector: &str) -> Result<Vec<NodeId>, EngineError> {
        self.doc
            .query_selector_all(selector)
            .map(|found| found.into_iter().map(domain_id).collect())
            .map_err(|_| invalid(selector))
    }

    /// True when `node` matches the selector.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidSelector`].
    pub fn matches(&self, node: NodeId, selector: &str) -> Result<bool, EngineError> {
        self.element(node)?;
        self.doc
            .matches_selector(blitz_id(node), selector)
            .map_err(|_| invalid(selector))
    }

    /// The parent element of a node, or `None` for the root element, a removed node, or an
    /// id this document does not know.
    #[must_use]
    pub fn parent_element(&self, node: NodeId) -> Option<NodeId> {
        let parent = self.doc.get_node(blitz_id(node))?.parent?;
        self.doc
            .get_node(parent)
            .filter(|p| p.is_element())
            .map(|p| domain_id(p.id))
    }

    /// The element with this `id` attribute.
    #[must_use]
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.doc.get_element_by_id(id).map(domain_id)
    }

    /// The topmost element at a point in viewport CSS pixels, or `None` outside the viewport.
    /// Call [`resolve`](Self::resolve) first so layout is current.
    #[must_use]
    pub fn node_at_point(&self, point: Point) -> Option<NodeId> {
        self.doc
            .element_from_point(point.x.get(), point.y.get())
            .map(domain_id)
    }

    /// The border box of an element in viewport CSS pixels. Call [`resolve`](Self::resolve)
    /// first; before that every box is empty. An element without a box has an empty rect.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    #[expect(
        clippy::cast_possible_truncation,
        reason = "layout values are small CSS pixel counts; f32 is the domain's precision"
    )]
    pub fn rect_of(&self, node: NodeId) -> Result<Rect, EngineError> {
        self.element(node)?;
        // An element with no box (display: none, an empty inline) has an empty rect.
        let Some(b) = self.doc.get_client_bounding_rect(blitz_id(node)) else {
            return Ok(Rect::default());
        };
        Ok(Rect::from_xywh(
            b.x as f32,
            b.y as f32,
            b.width as f32,
            b.height as f32,
        ))
    }

    /// The border box of every element, in document order.
    #[must_use]
    pub fn layout_snapshot(&self) -> LayoutSnapshot {
        let mut boxes = Vec::new();
        let mut stack: Vec<blitz_dom::NodeId> = self
            .doc
            .try_root_element()
            .map(|n| n.id)
            .into_iter()
            .collect();
        while let Some(id) = stack.pop() {
            let Some(node) = self.doc.get_node(id) else {
                continue;
            };
            if node.is_element()
                && let Ok(rect) = self.rect_of(domain_id(id))
            {
                boxes.push(NodeBox {
                    node: domain_id(id),
                    rect,
                });
            }
            stack.extend(node.children.iter().rev().copied());
        }
        LayoutSnapshot::new(boxes)
    }

    /// The resolved value of a property as `getComputedStyle()` would serialise it, or an
    /// empty string for a property the engine does not know. Layout-dependent properties
    /// (`width`, margins) are used values, so [`resolve`](Self::resolve) first.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`], or
    /// [`EngineError::InvalidName`] for a malformed property name.
    pub fn computed_style(&self, node: NodeId, property: &str) -> Result<String, EngineError> {
        self.element(node)?;
        super::names::property(property)?;
        Ok(self.doc.resolved_style_value(blitz_id(node), property))
    }

    /// Evaluates an `@supports` condition (`(display: grid)`, `selector(:has(a))`) or a bare
    /// declaration the way the engine's own `@supports` rules do.
    #[must_use]
    pub fn supports(&self, condition: &str) -> bool {
        self.doc.css_supports_condition(condition)
    }

    /// True when the engine accepts `value` for `property`, as `CSS.supports(property, value)`
    /// would. A `false` also covers properties the engine does not know.
    #[must_use]
    pub fn declaration_is_valid(&self, property: &str, value: &str) -> bool {
        self.doc.css_declaration_is_valid(property, value)
    }

    /// The transform the engine resolved for an element (`transform`, `translate`, `scale`,
    /// `rotate` combined), or `None` when it has none. Call [`resolve`](Self::resolve) first.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    #[expect(
        clippy::cast_possible_truncation,
        clippy::many_single_char_names,
        reason = "matrix entries are small; f32 is the domain's precision; a to f are the CSS names"
    )]
    pub fn transform_of(&self, node: NodeId) -> Result<Option<Affine2>, EngineError> {
        let element = self.element(node)?;
        Ok(element.transform().as_ref().map(|t| {
            let [a, b, c, d, e, f] = t.as_coeffs();
            Affine2 {
                a: a as f32,
                b: b as f32,
                c: c as f32,
                d: d as f32,
                e: e as f32,
                f: f as f32,
            }
        }))
    }

    /// The CSS text the engine kept for the rule at `path` in a stylesheet returned by
    /// [`add_stylesheet`](Self::add_stylesheet) (`[0]` is its first rule, `[0, 0]` the first
    /// rule nested in it), or `None` when there is no such rule. A rule the parser dropped
    /// leaves no entry, which is how the support matrix tells "not parsed" from "ignored".
    #[must_use]
    pub fn rule_css_text(&self, sheet: NodeId, path: &[usize]) -> Option<String> {
        self.doc
            .stylesheet_rule_info(blitz_id(sheet), path)
            .map(|info| info.css_text)
    }

    /// The number of rules at `path` in a stylesheet (`[]` is the top level).
    #[must_use]
    pub fn rule_count(&self, sheet: NodeId, path: &[usize]) -> Option<usize> {
        self.doc.stylesheet_rule_count(blitz_id(sheet), path)
    }

    /// The concatenated text of a node and its descendants.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`].
    pub fn text_content(&self, node: NodeId) -> Result<String, EngineError> {
        Ok(self.node(node)?.text_content())
    }
}

fn invalid(selector: &str) -> EngineError {
    EngineError::InvalidSelector {
        selector: selector.to_owned(),
    }
}
