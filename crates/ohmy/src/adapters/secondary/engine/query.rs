//! Reading the document: selectors, hit testing, layout boxes, and computed style.
//!
//! Everything that asks Blitz to compute (matching, layout reads, style resolution) runs under
//! [`EngineDocument::guard`], so a panic there is returned as an error. Lookups that only read a
//! node's stored data do not.

use blitz_dom::Node;
use style::values::computed::CSSPixelLength;

use crate::domain::geometry::{Point, Rect};
use crate::domain::ids::NodeId;
use crate::domain::layout_snapshot::LayoutSnapshot;
use crate::domain::transform::Affine2;

use super::document::EngineDocument;
use super::error::EngineError;
use super::snapshot;

pub(super) fn blitz_id(id: NodeId) -> blitz_dom::NodeId {
    blitz_dom::NodeId::from_u64(id.0)
}

pub(super) fn domain_id(id: blitz_dom::NodeId) -> NodeId {
    NodeId(id.as_u64())
}

impl EngineDocument {
    /// The node, or [`EngineError::NodeNotFound`] for an id that is stale or foreign, or
    /// [`EngineError::Poisoned`] after an engine panic.
    pub(super) fn node(&self, id: NodeId) -> Result<&Node, EngineError> {
        self.check_alive()?;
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
    /// Returns [`EngineError::InvalidSelector`] when the selector does not parse, and
    /// [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn query_selector(&self, selector: &str) -> Result<Option<NodeId>, EngineError> {
        self.guard("query_selector", |doc| doc.query_selector(selector))?
            .map(|found| found.map(domain_id))
            .map_err(|_| invalid(selector))
    }

    /// Every element matching a selector, in document order.
    ///
    /// # Errors
    ///
    /// The same as [`query_selector`](Self::query_selector).
    pub fn query_selector_all(&self, selector: &str) -> Result<Vec<NodeId>, EngineError> {
        self.guard("query_selector_all", |doc| doc.query_selector_all(selector))?
            .map(|found| found.into_iter().map(domain_id).collect())
            .map_err(|_| invalid(selector))
    }

    /// True when `node` matches the selector.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`],
    /// [`EngineError::InvalidSelector`], [`EngineError::EnginePanic`], or
    /// [`EngineError::Poisoned`].
    pub fn matches(&self, node: NodeId, selector: &str) -> Result<bool, EngineError> {
        self.element(node)?;
        self.guard("matches", |doc| {
            doc.matches_selector(blitz_id(node), selector)
        })?
        .map_err(|_| invalid(selector))
    }

    /// The parent element of a node, or `None` for the root element, a removed node, or an
    /// id this document does not know.
    #[must_use]
    pub fn parent_element(&self, node: NodeId) -> Option<NodeId> {
        self.check_alive().ok()?;
        let parent = self.doc.get_node(blitz_id(node))?.parent?;
        self.doc
            .get_node(parent)
            .filter(|p| p.is_element())
            .map(|p| domain_id(p.id))
    }

    /// The block container of a node: the nearest ancestor that establishes a block
    /// container for what it holds.
    ///
    /// The line box a node sits in takes its strut from the block container, not from the
    /// node's own parent: an inline ancestor passes the line box on to the block
    /// container above it.
    #[must_use]
    pub(super) fn block_container(&self, node: NodeId) -> Option<NodeId> {
        let mut current = self.parent_element(node)?;
        let mut steps = 0_usize;
        loop {
            steps = steps.saturating_add(1);
            if steps > self.limits.max_dom_depth {
                return None;
            }
            let display = self.computed_style(current, "display").ok()?;
            if display.trim() != "inline" {
                return Some(current);
            }
            current = self.parent_element(current)?;
        }
    }

    /// The tag name of an element, in lower case for HTML elements.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn tag_name(&self, node: NodeId) -> Result<String, EngineError> {
        let element = self.element(node)?;
        Ok(element
            .element_data()
            .map_or_else(String::new, |e| e.name.local.to_string()))
    }

    /// The node after `node` under the same parent, if any.
    #[must_use]
    pub fn next_sibling(&self, node: NodeId) -> Option<NodeId> {
        let id = blitz_id(node);
        let parent = self.doc.get_node(id)?.parent?;
        let siblings = &self.doc.get_node(parent)?.children;
        let at = siblings.iter().position(|c| *c == id)?;
        siblings.get(at.checked_add(1)?).copied().map(domain_id)
    }

    /// The element with this `id` attribute.
    #[must_use]
    pub fn element_by_id(&self, id: &str) -> Option<NodeId> {
        self.guard("element_by_id", |doc| {
            doc.get_element_by_id(id).map(domain_id)
        })
        .ok()
        .flatten()
    }

    /// The topmost element at a point in viewport CSS pixels, or `None` outside the viewport.
    /// Call [`resolve`](Self::resolve) first so layout is current.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NeedsResolve`] when the tree changed since the last resolve, and
    /// [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn node_at_point(&self, point: Point) -> Result<Option<NodeId>, EngineError> {
        self.check_layout_fresh("node_at_point")?;
        self.guard("node_at_point", |doc| {
            doc.element_from_point(point.x.get(), point.y.get())
                .map(domain_id)
        })
    }

    /// The border box of an element in viewport CSS pixels. Call [`resolve`](Self::resolve)
    /// first; before that every box is empty. An element without a box has an empty rect.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`],
    /// [`EngineError::NeedsResolve`] when the tree changed since the last resolve (Blitz
    /// panics on the box of a node it no longer lays out), [`EngineError::EnginePanic`], or
    /// [`EngineError::Poisoned`].
    #[expect(
        clippy::cast_possible_truncation,
        reason = "layout values are small CSS pixel counts; f32 is the domain's precision"
    )]
    pub fn rect_of(&self, node: NodeId) -> Result<Rect, EngineError> {
        self.element(node)?;
        self.check_layout_fresh("rect_of")?;
        // An element with no box (display: none, an empty inline) has an empty rect.
        let Some(b) = self.guard("rect_of", |doc| {
            doc.get_client_bounding_rect(blitz_id(node))
        })?
        else {
            return Ok(Rect::default());
        };
        Ok(Rect::from_xywh(
            b.x as f32,
            b.y as f32,
            b.width as f32,
            b.height as f32,
        ))
    }

    /// The border box of every element, in document order. One pass over the tree: the time
    /// grows with the number of elements and not with the square of the elements in a
    /// paragraph, which asking [`rect_of`](Self::rect_of) for each span would.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NeedsResolve`] when the tree changed since the last resolve, and
    /// [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn layout_snapshot(&self) -> Result<LayoutSnapshot, EngineError> {
        self.check_layout_fresh("layout_snapshot")?;
        self.guard("layout_snapshot", |doc| snapshot::layout_snapshot_of(doc))
    }

    /// The resolved value of a property as `getComputedStyle()` would serialise it, or an
    /// empty string for a property the engine does not know. Layout-dependent properties
    /// (`width`, margins) are used values, so [`resolve`](Self::resolve) first.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`], [`EngineError::NotAnElement`],
    /// [`EngineError::InvalidName`] for a malformed property name, [`EngineError::NeedsResolve`]
    /// for an element that has no style yet (before the first resolve, or added since), and
    /// [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn computed_style(&self, node: NodeId, property: &str) -> Result<String, EngineError> {
        // Stylo asserts when asked for the style of an element it has not styled, which would
        // poison the document; the question has no answer yet.
        if self.element(node)?.primary_styles().is_none() {
            return Err(EngineError::NeedsResolve {
                operation: "computed_style",
            });
        }
        super::names::property(property)?;
        let value = self.guard("computed_style", |doc| {
            doc.resolved_style_value(blitz_id(node), property)
        })?;
        // A line height the engine wrote stands in for `normal`, which is what the cascade
        // computed before it: the computed value of `line-height: normal` is `normal`, and
        // the engine's own value is the line box it works out, not a declaration the author
        // wrote.
        if property.eq_ignore_ascii_case("line-height")
            && self.line_heights.borrow().contains_key(&node)
        {
            return Ok("normal".to_owned());
        }
        // The bottom margin the engine wrote stands in for the author's own: the computed
        // value of `margin-bottom` is the margin the author gave, and the engine's own
        // margin is what takes the space below the line's baseline back.
        if property.eq_ignore_ascii_case("margin-bottom")
            && let Some((author, written)) = self.baseline_margins.borrow().get(&node)
            && written.trim() == value.trim()
        {
            return Ok(author.clone());
        }
        Ok(value)
    }

    /// Evaluates an `@supports` condition (`(display: grid)`, `selector(:has(a))`) or a bare
    /// declaration the way the document's own `@supports` rules are answered: through the CSS
    /// shim, so a feature the engine parses but ohmy does not implement is false. False on a
    /// poisoned document.
    #[must_use]
    pub fn supports(&self, condition: &str) -> bool {
        let condition = self.shim_condition(condition);
        self.guard("supports", |doc| doc.css_supports_condition(&condition))
            .unwrap_or(false)
    }

    /// True when the engine accepts `value` for `property`, as `CSS.supports(property, value)`
    /// would. A `false` also covers properties the engine does not know, and a poisoned
    /// document.
    #[must_use]
    pub fn declaration_is_valid(&self, property: &str, value: &str) -> bool {
        self.guard("declaration_is_valid", |doc| {
            doc.css_declaration_is_valid(property, value)
        })
        .unwrap_or(false)
    }

    /// The transform the engine resolved for an element (`transform`, `translate`, `scale`,
    /// `rotate` combined), or `None` when it has none. Call [`resolve`](Self::resolve) first.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn transform_of(&self, node: NodeId) -> Result<Option<Affine2>, EngineError> {
        let element = self.element(node)?;
        Ok(css_transform(element))
    }

    /// The CSS text the engine kept for the rule at `path` in a stylesheet returned by
    /// [`add_stylesheet`](Self::add_stylesheet) (`[0]` is its first rule, `[0, 0]` the first
    /// rule nested in it), or `None` when there is no such rule. A rule the parser dropped
    /// leaves no entry, which is how the support matrix tells "not parsed" from "ignored".
    #[must_use]
    pub fn rule_css_text(&self, sheet: NodeId, path: &[usize]) -> Option<String> {
        self.guard("rule_css_text", |doc| {
            doc.stylesheet_rule_info(blitz_id(sheet), path)
                .map(|info| info.css_text)
        })
        .ok()
        .flatten()
    }

    /// The number of rules at `path` in a stylesheet (`[]` is the top level).
    #[must_use]
    pub fn rule_count(&self, sheet: NodeId, path: &[usize]) -> Option<usize> {
        self.guard("rule_count", |doc| {
            doc.stylesheet_rule_count(blitz_id(sheet), path)
        })
        .ok()
        .flatten()
    }

    /// The concatenated text of a node and its descendants.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::Poisoned`].
    pub fn text_content(&self, node: NodeId) -> Result<String, EngineError> {
        Ok(self.node(node)?.text_content())
    }
}

impl EngineDocument {
    /// Takes the transform away from every box whose transform empties it, so that the hit
    /// test does not hand it the pointer events meant for what is under it.
    ///
    /// Blitz's hit test inverts the transform of the box it is in, and a transform with no
    /// area left in it (a `scale: 0 1`, the guide's hidden underline) inverts to nothing:
    /// the coordinates that come back are not numbers, and a box whose coordinates are not
    /// numbers matches every point of the viewport.
    ///
    /// A box with no transform is hit where it was laid out, which is where Chrome hits a
    /// box it cannot see.
    pub(super) fn clear_emptied_transforms(&mut self) -> Result<(), EngineError> {
        let limit = self.limits.max_dom_depth.saturating_mul(4);
        self.guard_mut_own("clear_emptied_transforms", |doc| {
            let mut stack = vec![doc.root_element().id];
            let mut emptied = Vec::new();
            let mut steps = 0_usize;
            while let Some(id) = stack.pop() {
                steps = steps.saturating_add(1);
                if steps > limit {
                    break;
                }
                let Some(node) = doc.get_node(id) else {
                    continue;
                };
                if transform_empties_the_box(node) {
                    emptied.push(id);
                }
                // The before and after boxes are their own nodes, not children.
                stack.extend(node.before());
                stack.extend(node.after());
                if let Some(children) = node.paint_children.borrow().as_ref() {
                    stack.extend(children.iter().copied());
                }
            }
            for id in emptied {
                if let Some(node) = doc.get_node_mut(id) {
                    *node.transform_mut() = None;
                }
            }
        })
    }
}

fn invalid(selector: &str) -> EngineError {
    EngineError::InvalidSelector {
        selector: selector.to_owned(),
    }
}

/// An element's transform in CSS pixels, about its border box's top-left corner, resolved from
/// its computed style and laid-out size now.
///
/// Not Blitz's `Node::transform`: that is a copy made during the last layout, in device pixels
/// at that layout's scale. Read before a cascade, as the transitions do to learn what an element
/// showed, it is stale, and divided by a scale that has changed since it doubled every
/// translation in a window (`translate: 80px` with a transition landed at 160px).
#[expect(
    clippy::cast_possible_truncation,
    clippy::many_single_char_names,
    reason = "matrix entries are small; f32 is the domain's precision; a to f are the CSS names"
)]
pub(super) fn css_transform(node: &blitz_dom::Node) -> Option<Affine2> {
    let style = node.primary_styles()?;
    let size = node.final_layout().size;
    let reference = euclid::default::Rect::new(
        euclid::default::Point2D::new(CSSPixelLength::new(0.0), CSSPixelLength::new(0.0)),
        euclid::default::Size2D::new(
            CSSPixelLength::new(size.width),
            CSSPixelLength::new(size.height),
        ),
    );
    let [a, b, c, d, e, f] =
        blitz_dom::resolve_2d_transform(style.get_box(), reference)?.as_coeffs();
    Some(Affine2 {
        a: a as f32,
        b: b as f32,
        c: c as f32,
        d: d as f32,
        e: e as f32,
        f: f as f32,
    })
}

/// True when the element's transform empties its box: the linear part of the matrix has no
/// area left, so there is nothing to paint in it and nothing to hit with it.
///
/// A `scale: 0 1` (the guide's hidden underline) maps the box onto a line. Chrome paints
/// nothing for such a box, and so must the engine: the line it would draw is the box's whole
/// width, which is the line the guide is hiding.
pub(super) fn transform_empties_the_box(node: &blitz_dom::Node) -> bool {
    let Some(transform) = css_transform(node) else {
        return false;
    };
    // The area of the transformed box is the area of the box times the determinant of the
    // matrix's linear part.
    let determinant = transform
        .a
        .mul_add(transform.d, -(transform.b * transform.c));
    determinant == 0.0
}
