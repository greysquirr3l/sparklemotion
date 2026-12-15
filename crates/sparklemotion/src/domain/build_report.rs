//! What a display list build returns besides the items: the resources and the features it left
//! out.

use super::display_list::DisplayList;
use super::ids::NodeId;
use super::resources::ResourceTable;

/// The reason a piece of CSS was not turned into display items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiagnosticKind {
    /// `border-image` has no display item; the element keeps its ordinary border (see
    /// `docs/architecture.md`).
    BorderImageSkipped,
    /// An `<img>` or CSS image whose bytes the engine could not decode: the box paints without
    /// it.
    UndecodableImage,
    /// A `background-image` or `mask-image` that is not a `url()` or a gradient (`image-set()`,
    /// `cross-fade()`, `element()`, paint worklets).
    UnsupportedImageValue,
    /// A `clip-path` the builder cannot turn into a path (`url()`, `path()` and `shape()`
    /// functions).
    ClipPathSkipped,
    /// A gradient interpolates in a space the domain does not model (HSL, HWB, Lab, LCH, XYZ,
    /// Oklch hue arcs); it uses sRGB or Oklab instead.
    GradientSpaceApproximated,
    /// A tiled background layer needs more tiles than the builder will emit.
    TileLimit,
    /// A table row, column or collapsed-border painting step the builder does not do.
    TablePaintSkipped,
    /// A font or image was left out because the resource budget was used up.
    ResourceBudget,
    /// A run has variable-font coordinates that its font's `fvar` table cannot explain (the file
    /// did not parse, or the axis count differs), so the run keeps its glyphs and loses its axis
    /// values. Synthetic bold and italic and axis values the font describes are carried on the
    /// run and are not reported.
    FontSynthesisDropped,
    /// A form control or sub-document whose content is painted by a later task.
    ControlSkipped,
    /// A list on one element was cut to the builder's per-list cap: shadow layers or background
    /// layers beyond the first 64 (the lowest layers are dropped), or a gradient with more than
    /// 256 stops (the gradient layer is not painted).
    ListTruncated,
    /// `background-clip: text`, which needs the glyph outlines as a clip and which the style
    /// engine drops at parse time. The element's background (colour and layers) is not painted at
    /// all, so the text stays visible instead of sitting under a solid block. Found in the
    /// document's `<style>` text and `style` attributes only, not in linked stylesheets.
    BackgroundClipTextUnsupported,
    /// `mask-image` or `mask` with more than one layer: only the first layer is applied.
    MaskLayersDropped,
}

/// One kind of problem, with the first node it happened on and how many times it happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildDiagnostic {
    /// What was skipped.
    pub kind: DiagnosticKind,
    /// The first node that hit it.
    pub first_node: NodeId,
    /// How many times it happened.
    pub count: usize,
}

/// A built display list with the resources its items use and what could not be painted.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayListBuild {
    /// The items in paint order, with balanced clips and stacking contexts.
    pub list: DisplayList,
    /// The fonts and images the items refer to, one entry per distinct content.
    pub resources: ResourceTable,
    /// Features the builder skipped, one entry per kind.
    pub diagnostics: Vec<BuildDiagnostic>,
    /// The opacity and transform transitions running when the list was built. Each element
    /// they animate has a stacking context, whatever its value now, so a frame can bind
    /// their values ([`DisplayList::bind`]) without a new list.
    pub bindings: Vec<crate::domain::binding::Binding>,
    /// The containers of the document that snap, with the areas they snap to. A scroll of one
    /// of them is clamped to the positions its areas align at.
    pub snap: Vec<crate::domain::snap::SnapContainer>,
}
