//! The quirks-mode rules for the root and the body of a quirks-mode document.
//!
//! In quirks mode the `html` element fills the viewport and the `body` element fills the
//! `html` element (the quirks standard, §3.6 and §3.7). Both rules are about the *used* height
//! of a box, and a used height is not something a stylesheet can say: the rule is a border box
//! of the viewport's height less the box's own margins, and no `height` or `min-height`
//! declaration can say that. The layout applies the rules here instead, as a minimum height on
//! the two boxes.
//!
//! A minimum is what the rules come to: they take the larger of the viewport's height and the
//! height the box would have anyway, so a document whose content is taller than the viewport
//! still grows with its content, and one whose content is shorter has the viewport's height.

use style::properties::ComputedValues;
use style::properties::generated::longhands::box_sizing::computed_value::T as BoxSizing;
use style::values::computed::length_percentage::Unpacked;
use style::values::computed::{BorderSideWidth, LengthPercentage};
use style::values::generics::length::{GenericMargin, GenericSize};
use style::values::generics::NonNegative;
use style::values::specified::border::BorderStyle;
use style::values::specified::box_::{Display, DisplayInside, DisplayOutside};

use blitz_traits::node_id::NodeId;

use crate::document::BaseDocument;
use crate::node::Node;
use crate::quirks::QuirksMode;

/// A margin value: a length, a percentage, `auto`, or one of the anchor-sizing functions.
type MarginVal = GenericMargin<LengthPercentage>;
/// A `height` or `width` value.
type Size = GenericSize<NonNegative<LengthPercentage>>;

/// The minimum heights the quirks-mode rules give the root and the body of a document.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Floors {
    /// The document element and the minimum height the rules give it, in the terms of the box's
    /// own `box-sizing`.
    pub(crate) root: Option<(NodeId, f32)>,
    /// The body element and the minimum height the rules give it, in the terms of the box's own
    /// `box-sizing`.
    pub(crate) body: Option<(NodeId, f32)>,
}

/// The measurements the rules need from a box.
struct Edges {
    /// The used margins on the block axis, top and bottom together.
    block_margin: f32,
    /// The used padding and border on the block axis, top and bottom together.
    block_padding_border: f32,
    /// Whether the box's height is its border box rather than its content box.
    border_box: bool,
    /// The box's own `min-height`, in the terms of its `box-sizing`.
    min_height: Option<f32>,
}

/// The floors for a document, from the mode it is in.
pub(crate) fn floors_for(doc: &BaseDocument) -> Floors {
    // The rules fill the viewport. A document laid out into a box of its own has no viewport
    // to fill, so the rules do not apply to it.
    if !doc.quirks_fills_viewport() {
        return Floors::default();
    }
    let root = doc.try_root_element();
    let body = root.and_then(|root| body_of(doc, root));
    let viewport = doc.stylist.device().au_viewport_size();
    Floors::for_document(
        doc.quirks_mode(),
        root,
        body,
        (
            viewport.width.to_f32_px(),
            viewport.height.to_f32_px(),
        ),
    )
}

/// The document's body element, if it has one.
fn body_of<'doc>(doc: &'doc BaseDocument, root: &Node) -> Option<&'doc Node> {
    root.children.iter().find_map(|id| {
        let node = doc.get_node(*id)?;
        node.data.downcast_element()
            .is_some_and(|element| element.name.local == markup5ever::local_name!("body"))
            .then_some(node)
    })
}

impl Floors {
    /// The floors for a document in `mode`.
    ///
    /// `root` is the document element and `body` the document's body element; `viewport` is
    /// the size of the initial containing block in CSS pixels.
    pub(crate) fn for_document(
        mode: QuirksMode,
        root: Option<&Node>,
        body: Option<&Node>,
        viewport: (f32, f32),
    ) -> Floors {
        let mut floors = Floors::default();
        if mode != QuirksMode::Quirks {
            return floors;
        }
        let (width, height) = viewport;
        let Some(root) = root else {
            return floors;
        };
        let Some(root_style) = root.primary_styles() else {
            return floors;
        };
        // The root element fills the viewport only when its height is not set (§3.6): a root
        // element with a height of its own is laid out by the CSS rules alone.
        if height_is_auto(&root_style) {
            let Some(root_edges) = edges(&root_style, width, height) else {
                return floors;
            };
            // The root element's border box is the viewport's height less its own margins.
            let root_border_box = height - root_edges.block_margin;
            let root_content_box = root_border_box - root_edges.block_padding_border;
            floors.root = Some((
                root.id,
                minimum(
                    root_border_box,
                    root_content_box,
                    root_edges.border_box,
                    root_edges.min_height,
                ),
            ));
        }

        // The body fills the html element: its border box is the html element's content box
        // less its own margins (§3.7). The rule does not depend on the html element's height
        // being unset, so it applies to a root element with a height of its own too.
        let Some(body) = body else {
            return floors;
        };
        let Some(body_style) = body.primary_styles() else {
            return floors;
        };
        if !height_is_auto(&body_style) || !body_is_in_flow(&body_style) {
            return floors;
        }
        let Some(root_content_box) = root_content_box(&root_style, width, height) else {
            return floors;
        };
        // The body's margins and padding resolve against the html element's content width.
        let Some(root_margins) = block_margins(&root_style, width) else {
            return floors;
        };
        let containing_width = width - root_margins - inline_padding_border(&root_style, width);
        let Some(body_edges) = edges(&body_style, containing_width, root_content_box) else {
            return floors;
        };
        let body_border_box = root_content_box - body_edges.block_margin;
        let body_content_box = body_border_box - body_edges.block_padding_border;
        floors.body = Some((
            body.id,
            minimum(
                body_border_box,
                body_content_box,
                body_edges.border_box,
                body_edges.min_height,
            ),
        ));
        floors
    }
}

/// The minimum height a box gets, in the terms of its own `box-sizing`.
fn minimum(
    border_box: f32,
    content_box: f32,
    sizes_with_border_box: bool,
    own_min_height: Option<f32>,
) -> f32 {
    let floor = if sizes_with_border_box {
        border_box
    } else {
        content_box
    };
    // The box's own `min-height` is a floor as well, and the larger of the two wins.
    own_min_height.map_or(floor, |own| own.max(floor))
}

/// How many ancestors the quirks-mode rule for the percentage height walks up. A document's
/// tree is not that deep, and the cap keeps a cycle in the tree from looping forever.
const MAX_ANCESTORS: usize = 64;

/// The height a percentage height resolves against in quirks mode (the quirks standard, §3.5).
///
/// In quirks mode a percentage height does not resolve against the containing block alone: it
/// resolves against the content height of the nearest ancestor whose height is definite, and
/// against the viewport when there is none. An ancestor whose height is not set is skipped, and
/// the walk stops at an ancestor that is out of flow or is not a block container, where the
/// percentage resolves against that ancestor's height instead.
///
/// `None` is the case the CSS rules alone give: the percentage has no definite basis, so it
/// computes as `auto` and the box is as tall as its content.
pub(crate) fn height_basis(doc: &BaseDocument, node: &Node) -> Option<f32> {
    // The rule is a quirks-mode rule. In standards mode the percentage resolves against the
    // containing block alone, which the layout does by itself.
    if doc.quirks_mode() != QuirksMode::Quirks {
        return None;
    }
    let styles = node.primary_styles()?;
    let styles = &**styles;
    if !rule_applies(styles) {
        return None;
    }
    basis_of(doc, node, 0)
}

/// Whether the quirks-mode rule for the width of a table cell applies to the inline
/// formatting context whose root is `node` (the quirks standard, §3.8).
///
/// The rule applies in quirks mode to an inline formatting context whose containing block is a
/// table cell whose width is automatic. The inline-level replaced elements of that context then
/// have no soft wrap opportunity before or after them, so the cell's min-content width is the
/// sum of their widths rather than the largest of them. The rule is only about the width: the
/// line still wraps where it would otherwise.
pub(crate) fn cell_width_quirk_applies(doc: &BaseDocument, node: &Node) -> bool {
    if doc.quirks_mode() != QuirksMode::Quirks {
        return false;
    }
    let Some(styles) = node.primary_styles() else {
        return false;
    };
    let styles = &**styles;
    // The inline formatting context's containing block must be a table cell.
    if !matches!(styles.get_box().display.inside(), DisplayInside::TableCell) {
        return false;
    }
    // The rule applies when the cell's width is automatic.
    matches!(styles.get_position().width, Size::Auto)
}

/// Whether the quirks-mode rule for the percentage height applies to a box: its height is a
/// percentage, its position is relative, static or sticky, and it is not part of a table
/// (§3.5).
fn rule_applies(style: &ComputedValues) -> bool {
    let percentage = match &style.get_position().height {
        Size::LengthPercentage(length) => matches!(length.0.unpack(), Unpacked::Percentage(_)),
        _ => false,
    };
    if !percentage {
        return false;
    }
    let position = stylo_taffy::convert::position(style.get_box().position);
    if !matches!(
        position,
        taffy::Position::Relative | taffy::Position::Static | taffy::Position::Sticky
    ) {
        return false;
    }
    !matches!(
        style.get_box().display.inside(),
        DisplayInside::TableRow
            | DisplayInside::TableRowGroup
            | DisplayInside::TableHeaderGroup
            | DisplayInside::TableFooterGroup
            | DisplayInside::TableCell
    )
}

/// The basis a percentage height of `node` resolves against, walking up the ancestors.
fn basis_of(doc: &BaseDocument, node: &Node, depth: usize) -> Option<f32> {
    if depth > MAX_ANCESTORS {
        return None;
    }
    // The root element's containing block is the initial containing block, whose height is the
    // viewport's height.
    if doc
        .try_root_element()
        .is_some_and(|root| root.id == node.id)
    {
        return initial_containing_block_height(doc);
    }
    let mut current = node.parent;
    while let Some(id) = current {
        let Some(ancestor) = doc.get_node(id) else {
            break;
        };
        let Some(styles) = ancestor.primary_styles() else {
            break;
        };
        let styles = &**styles;
        // The walk stops at an ancestor that is out of flow, or that is not a block container:
        // the percentage resolves against that ancestor's height.
        let stops = is_out_of_flow(styles) || !is_block_container(styles);
        match &styles.get_position().height {
            // The height is not set. The root element and the body fill the viewport in quirks
            // mode (§3.6 and §3.7), so their heights are definite. Any other ancestor with no
            // height of its own is skipped, unless the walk stops there.
            Size::Auto => {
                if stops {
                    return None;
                }
                if let Some(height) = filled_height(doc, ancestor, styles) {
                    return Some(height);
                }
            }
            Size::LengthPercentage(length) => match length.0.unpack() {
                // The height is a length: it is the basis.
                Unpacked::Length(length) => return Some(content_height(styles, length.px())),
                // The height is a percentage: it resolves against the ancestor's own basis.
                Unpacked::Percentage(percentage) => {
                    let basis = basis_of(doc, ancestor, depth + 1)?;
                    return Some(content_height(styles, percentage.0 * basis));
                }
                // A `calc()` is left to the layout.
                Unpacked::Calc(_) => return None,
            },
            // The other sizing keywords are not a definite height.
            _ => return None,
        }
        current = ancestor.parent;
    }
    None
}

/// The content height of the root element or the body in quirks mode, where they fill the
/// viewport (§3.6 and §3.7), or `None` for any other box.
fn filled_height(doc: &BaseDocument, node: &Node, style: &ComputedValues) -> Option<f32> {
    // A document laid out into a box of its own has no viewport to fill, so the rules do not
    // apply to it and the walk ends without a basis.
    if !doc.quirks_fills_viewport() {
        return None;
    }
    let root = doc.try_root_element()?;
    let viewport = doc.stylist.device().au_viewport_size();
    let width = viewport.width.to_f32_px();
    let height = viewport.height.to_f32_px();
    if node.id == root.id {
        // The root element's border box is the viewport's height less its margins.
        let margins = block_margins(style, width)?;
        return Some(content_box(style, height - margins));
    }
    let body = body_of(doc, root)?;
    if node.id == body.id {
        // The body's border box is the root element's content box less its margins.
        let root_styles = root.primary_styles()?;
        let root_styles = &**root_styles;
        let root_content = root_content_box(root_styles, width, height)?;
        let root_margins = block_margins(root_styles, width)?;
        let root_content_width = width - root_margins - inline_padding_border(root_styles, width);
        let margins = block_margins(style, root_content_width)?;
        return Some(content_box(style, root_content - margins));
    }
    None
}

/// The height of the initial containing block, which is the viewport's height.
fn initial_containing_block_height(doc: &BaseDocument) -> Option<f32> {
    if !doc.quirks_fills_viewport() {
        return None;
    }
    let viewport = doc.stylist.device().au_viewport_size();
    Some(viewport.height.to_f32_px())
}

/// The content box of the root element: the viewport's height less its own margins when the
/// root has no height of its own (§3.6), or the height the root has.
fn root_content_box(root_styles: &ComputedValues, width: f32, viewport_height: f32) -> Option<f32> {
    let margins = block_margins(root_styles, width)?;
    match &root_styles.get_position().height {
        // The root element has no height of its own: it fills the viewport (§3.6).
        Size::Auto => Some(content_box(root_styles, viewport_height - margins)),
        Size::LengthPercentage(length) => match length.0.unpack() {
            Unpacked::Length(length) => Some(content_height(root_styles, length.px())),
            // The root's percentage resolves against the initial containing block.
            Unpacked::Percentage(percentage) => {
                Some(content_height(root_styles, percentage.0 * viewport_height))
            }
            Unpacked::Calc(_) => None,
        },
        _ => None,
    }
}

/// The content height of a box whose height is `height`: with the border box sizing, the
/// height less the padding and the border.
fn content_height(style: &ComputedValues, height: f32) -> f32 {
    if !matches!(style.get_position().box_sizing, BoxSizing::BorderBox) {
        return height;
    }
    (height - block_padding_border(style)).max(0.0)
}

/// The content box of a box whose border box is `border_box`: the border box less the padding
/// and the border.
fn content_box(style: &ComputedValues, border_box: f32) -> f32 {
    (border_box - block_padding_border(style)).max(0.0)
}

/// The padding and the border on the block axis of a box, in pixels.
fn block_padding_border(style: &ComputedValues) -> f32 {
    let padding = style.get_padding();
    let border = style.get_border();
    used_length(&padding.padding_top.0, 0.0).unwrap_or(0.0)
        + used_length(&padding.padding_bottom.0, 0.0).unwrap_or(0.0)
        + border_width(&border.border_top_width, border.border_top_style)
        + border_width(&border.border_bottom_width, border.border_bottom_style)
}

/// The margins on the block axis of a box, in pixels.
fn block_margins(style: &ComputedValues, containing_width: f32) -> Option<f32> {
    let margin = style.get_margin();
    Some(
        used_margin(&margin.margin_top, containing_width)?
            + used_margin(&margin.margin_bottom, containing_width)?,
    )
}

/// The padding and the border on the inline axis of a box, in pixels.
fn inline_padding_border(style: &ComputedValues, containing_width: f32) -> f32 {
    let padding = style.get_padding();
    let border = style.get_border();
    used_length(&padding.padding_left.0, containing_width).unwrap_or(0.0)
        + used_length(&padding.padding_right.0, containing_width).unwrap_or(0.0)
        + border_width(&border.border_left_width, border.border_left_style)
        + border_width(&border.border_right_width, border.border_right_style)
}

/// Whether a box is a block container or a table wrapper box, which the walk goes through.
fn is_block_container(style: &ComputedValues) -> bool {
    match (
        style.get_box().display.outside(),
        style.get_box().display.inside(),
    ) {
        (DisplayOutside::Block, DisplayInside::Flow | DisplayInside::FlowRoot) => true,
        // A table wrapper box.
        (DisplayOutside::InternalTable, _) => true,
        _ => false,
    }
}

/// Whether a box is out of flow, which the walk stops at.
fn is_out_of_flow(style: &ComputedValues) -> bool {
    matches!(
        stylo_taffy::convert::position(style.get_box().position),
        taffy::Position::Absolute | taffy::Position::Fixed
    )
}

/// Whether the box's height is not set, which is when the quirks-mode rules apply to it.
fn height_is_auto(style: &ComputedValues) -> bool {
    matches!(style.get_position().height, Size::Auto)
}

/// Whether the body is laid out in flow, which the quirks-mode rules ask for.
fn body_is_in_flow(style: &ComputedValues) -> bool {
    let position = stylo_taffy::convert::position(style.get_box().position);
    if matches!(position, taffy::Position::Absolute | taffy::Position::Fixed) {
        return false;
    }
    #[cfg(feature = "floats")]
    if !matches!(stylo_taffy::convert::float(style.clone_float()), taffy::Float::None) {
        return false;
    }
    !is_inline_level(&style.get_box().display)
}

/// Whether the box is inline-level, which the quirks-mode rules exclude.
fn is_inline_level(display: &Display) -> bool {
    match (display.outside(), display.inside()) {
        (DisplayOutside::Inline, _) => true,
        // An inline block is a flow root inside a block, as a flow root is.
        (DisplayOutside::Block, DisplayInside::FlowRoot) => true,
        _ => false,
    }
}

/// The measurements the rules need from a box, or `None` when one of them cannot be known
/// without laying the box out.
fn edges(
    style: &ComputedValues,
    containing_width: f32,
    containing_height: f32,
) -> Option<Edges> {
    let margin = style.get_margin();
    let block_margin = used_margin(&margin.margin_top, containing_width)?
        + used_margin(&margin.margin_bottom, containing_width)?;

    let padding = style.get_padding();
    let block_padding = used_length(&padding.padding_top.0, containing_width)?
        + used_length(&padding.padding_bottom.0, containing_width)?;

    let border = style.get_border();
    let block_border = border_width(&border.border_top_width, border.border_top_style)
        + border_width(&border.border_bottom_width, border.border_bottom_style);

    let min_height = match &style.get_position().height {
        Size::Auto => None,
        Size::LengthPercentage(length) => Some(used_length(&length.0, containing_height)?),
        // The sizing keywords are not lengths.
        _ => return None,
    };

    Some(Edges {
        block_margin,
        block_padding_border: block_padding + block_border,
        border_box: matches!(style.get_position().box_sizing, BoxSizing::BorderBox),
        min_height,
    })
}

/// The used width of a border side, in pixels. A border with no style has no width.
fn border_width(width: &BorderSideWidth, style: BorderStyle) -> f32 {
    if style.none_or_hidden() {
        return 0.0;
    }
    width.0.to_f32_px()
}

/// The used value of a margin, in pixels. A percentage resolves against the containing block's
/// width.
fn used_margin(value: &MarginVal, containing_width: f32) -> Option<f32> {
    match value {
        MarginVal::Auto => Some(0.0),
        MarginVal::LengthPercentage(length) => used_length(length, containing_width),
        // The anchor-sizing functions need the anchor, which the layout has not found yet.
        _ => None,
    }
}

/// The used value of a length or percentage, in pixels, or `None` when it is a `calc()`, which
/// the layout resolves itself.
fn used_length(value: &LengthPercentage, basis: f32) -> Option<f32> {
    match value.unpack() {
        Unpacked::Length(length) => Some(length.px()),
        Unpacked::Percentage(percentage) => Some(percentage.0 * basis),
        Unpacked::Calc(_) => None,
    }
}
