//! Limits on untrusted input, with defaults that are safe for a hostile document.
//!
//! Every limit has a [`LimitKind`] that names it in errors. A limit that trips returns an
//! [`EngineError::LimitExceeded`](super::EngineError::LimitExceeded) when the caller supplied
//! the input (HTML, a stylesheet) and a [`LoadError::LimitExceeded`](super::LoadError) when
//! the document asked for it (an image, a font, an `@import`). `docs/security.md` lists each
//! default and the reason for it.

use std::fmt;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;

/// The recorded-error cap used when no [`Limits`] is in play (see [`Limits::max_recorded_errors`]).
pub(super) const DEFAULT_RECORDED_ERRORS: usize = 256;

/// The default for [`Limits::max_selector_work`].
const DEFAULT_SELECTOR_WORK: usize = 2_400_000_000;

/// Which limit tripped. The `Display` form is the field name on [`Limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum LimitKind {
    /// Size of the HTML source text.
    HtmlBytes,
    /// Element nesting depth.
    DomDepth,
    /// Nodes in the parsed tree (elements, text, comments).
    NodeCount,
    /// Attributes on one element.
    AttributeCount,
    /// Columns one table row may span, summed over the `colspan` of its cells.
    TableColumns,
    /// Size of one stylesheet.
    StylesheetBytes,
    /// Size of one `style` attribute, or one inline style value set through the mutation API.
    InlineStyleBytes,
    /// Tokens in one selector.
    SelectorComplexity,
    /// Nesting of `@import` rules.
    ImportDepth,
    /// Width times height of one decoded image.
    ImagePixels,
    /// Width times height summed over every image of a document.
    TotalImagePixels,
    /// Size of one font file.
    FontBytes,
    /// Size of one loaded resource.
    ResourceBytes,
    /// Bytes loaded for one document, all resources together.
    TotalResourceBytes,
    /// Resources one document may ask for.
    ResourceRequests,
    /// Size of one `data:` URL.
    DataUrlBytes,
    /// CSS text a document's `<style>` nodes hold, all together. Enforced by the CSS shim.
    CssInputBytes,
    /// Nested `{` blocks in a stylesheet.
    CssNestingDepth,
    /// Rule blocks in a stylesheet.
    CssRules,
    /// Rewrites the CSS shim may apply to one document. Enforced by the CSS shim.
    CssRewrites,
    /// Estimated cascade work of the document's selectors (see `selector_work`).
    SelectorWork,
    /// Display items one build may emit (see `display_list`).
    DisplayItems,
    /// Display payload one build may allocate: items, glyphs, shadow layers and gradient stops
    /// together (see `display_list`).
    DisplayPayload,
}

impl LimitKind {
    /// Every kind, in the order [`Limits`] declares them.
    pub const ALL: [Self; 23] = [
        Self::HtmlBytes,
        Self::DomDepth,
        Self::NodeCount,
        Self::AttributeCount,
        Self::TableColumns,
        Self::StylesheetBytes,
        Self::InlineStyleBytes,
        Self::SelectorComplexity,
        Self::ImportDepth,
        Self::ImagePixels,
        Self::TotalImagePixels,
        Self::FontBytes,
        Self::ResourceBytes,
        Self::TotalResourceBytes,
        Self::ResourceRequests,
        Self::DataUrlBytes,
        Self::CssInputBytes,
        Self::CssNestingDepth,
        Self::CssRules,
        Self::CssRewrites,
        Self::SelectorWork,
        Self::DisplayItems,
        Self::DisplayPayload,
    ];

    /// The name of the [`Limits`] field that sets this limit.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::HtmlBytes => "max_text_bytes",
            Self::DomDepth => "max_dom_depth",
            Self::NodeCount => "max_node_count",
            Self::AttributeCount => "max_attributes_per_element",
            Self::TableColumns => "max_table_columns",
            Self::StylesheetBytes => "max_stylesheet_bytes",
            Self::InlineStyleBytes => "max_inline_style_bytes",
            Self::SelectorComplexity => "max_selector_complexity",
            Self::ImportDepth => "max_import_depth",
            Self::ImagePixels => "max_image_pixels",
            Self::TotalImagePixels => "max_total_image_pixels",
            Self::FontBytes => "max_font_bytes",
            Self::ResourceBytes => "max_resource_bytes",
            Self::TotalResourceBytes => "max_total_resource_bytes",
            Self::ResourceRequests => "max_resource_requests",
            Self::DataUrlBytes => "max_data_url_bytes",
            Self::CssInputBytes => "max_css_input_bytes",
            Self::CssNestingDepth => "max_css_nesting_depth",
            Self::CssRules => "max_css_rules",
            Self::CssRewrites => "max_css_rewrites",
            Self::SelectorWork => "max_selector_work",
            Self::DisplayItems => "max_display_items",
            Self::DisplayPayload => "max_display_payload",
        }
    }
}

impl fmt::Display for LimitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A limit that was crossed, before it is attached to a document or a URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Exceeded {
    pub(super) limit: LimitKind,
    /// The value when the check stopped. Scans stop at the first crossing, so this is
    /// `max + 1` for counts and the real size for byte and pixel sizes.
    pub(super) observed: u64,
    pub(super) max: u64,
}

/// Widens a count. A `usize` always fits in 64 bits on the platforms Sparklemotion supports; the
/// fallback keeps the call total.
pub(super) fn widen(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Caps on input from outside. The defaults are meant for untrusted documents; use
/// [`Limits::unlimited`] only for content you wrote yourself.
///
/// ```
/// # #[cfg(feature = "document")]
/// # {
/// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineError, EngineOptions, LimitKind, Limits};
///
/// let limits = Limits::default().with_limit(LimitKind::NodeCount, 10);
/// let html = "<p>1</p><p>2</p><p>3</p><p>4</p><p>5</p><p>6</p><p>7</p><p>8</p>";
/// let error = EngineDocument::from_html(html, EngineOptions::default().with_limits(limits))
///     .expect_err("too many nodes");
/// assert!(matches!(error, EngineError::LimitExceeded { limit: LimitKind::NodeCount, .. }));
/// # }
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Largest HTML source text, in bytes. Default 4 MiB.
    pub max_text_bytes: usize,
    /// Deepest element nesting. Default 128. Stylo and Taffy recurse once per level, and 1 MiB
    /// of stack survived 160 levels of the worst shapes measured in a release build (see
    /// `docs/security.md`); 512 KiB did not survive even 100.
    pub max_dom_depth: usize,
    /// Most nodes in one parsed tree. Default 20 000. Cascade and layout time grow faster than
    /// the node count, so this is a cost bound as much as a memory bound.
    pub max_node_count: usize,
    /// Most attributes on one element. Default 128.
    pub max_attributes_per_element: usize,
    /// Most columns one table row may span, summed over the `colspan` of its cells. Default
    /// 1000. Blitz counts table columns in a `u16`, so a wider row overflows that counter and
    /// the layout panics.
    pub max_table_columns: usize,
    /// Largest single stylesheet, in bytes. Default 1 MiB.
    pub max_stylesheet_bytes: usize,
    /// Largest `style` attribute value, or inline style value set through the mutation API, in
    /// bytes. Default 64 KiB.
    pub max_inline_style_bytes: usize,
    /// Most tokens in one selector. Default 512.
    pub max_selector_complexity: usize,
    /// Deepest `@import` chain below a linked stylesheet. Default 4. Blitz stops at 16 on its
    /// own.
    pub max_import_depth: usize,
    /// Most pixels in one decoded image. Default 16 777 216 (4096 by 4096, 64 MiB decoded).
    pub max_image_pixels: usize,
    /// Most pixels summed over every image a document loads. Default 67 108 864 (256 MiB
    /// decoded).
    pub max_total_image_pixels: usize,
    /// Largest font file, in bytes. Default 8 MiB.
    pub max_font_bytes: usize,
    /// Largest single loaded resource, in bytes. Default 8 MiB.
    pub max_resource_bytes: usize,
    /// Most bytes a document may load in total. Default 64 MiB.
    pub max_total_resource_bytes: usize,
    /// Most resources a document may ask for. Default 512. Requests over it are answered with
    /// an error and no bytes.
    pub max_resource_requests: usize,
    /// Largest `data:` URL, in bytes of URL text. Default 64 KiB.
    pub max_data_url_bytes: usize,
    /// Most resource failures kept between calls to `take_resource_errors`; the rest are
    /// counted in a trailing `LoadError::Overflow`. Default 256.
    pub max_recorded_errors: usize,
    /// CSS text a document's `<style>` nodes may hold together. Default 4 MiB. The CSS shim
    /// enforces it on every `<style>` text it reads; removing or replacing a sheet frees its
    /// share.
    pub max_css_input_bytes: usize,
    /// Deepest `{` nesting in a stylesheet. Default 32.
    pub max_css_nesting_depth: usize,
    /// Most rule blocks in one stylesheet. Default 50 000.
    pub max_css_rules: usize,
    /// Most rewrites the CSS shim may apply across one document's stylesheets. Default 100 000.
    /// Past it the rest of the CSS reaches the engine as written, and `take_css_diagnostics`
    /// reports where the shim stopped.
    pub max_css_rewrites: usize,
    /// Largest estimated cascade work, in nanoseconds on the machine the model was measured on.
    /// Default 2 400 000 000 (about 2.4 s). Blitz's cascade cannot be interrupted, and
    /// sibling-heavy selectors (`p:has(~ p ~ p)`, `p:nth-child(2n+1) + p`) cost time that grows
    /// faster than the node count, so the estimate charges selectors against the sibling count
    /// squared, the sibling position, and the number of rules times the number of nodes. A second
    /// estimate, held to the same limit, charges each rule for the elements that carry the name
    /// it is filed under, and covers `:last-child`, `:has()` and deep trees. See
    /// `docs/security.md` for what the default admits, how it was measured, and why it is an
    /// estimate and not a proof.
    pub max_selector_work: usize,
    /// Most display items one `build_display_list` call may emit. Default 1 000 000, 50 per node
    /// at the default node limit. The builder emits a bounded number of items per element, so the
    /// limit only trips for a document that stacks very many background layers or glyph runs.
    pub max_display_items: usize,
    /// Most payload units one `build_display_list` call may allocate. Default 4 000 000. A unit
    /// is one display item, one glyph, one shadow layer or one gradient stop, each a few dozen
    /// bytes, so the default bounds the list near 200 MB. It exists because the item count alone
    /// does not bound memory: one item can carry a long list. See `docs/security.md`.
    pub max_display_payload: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_text_bytes: 4 * MIB,
            max_dom_depth: 128,
            max_node_count: 20_000,
            max_attributes_per_element: 128,
            max_table_columns: 1000,
            max_stylesheet_bytes: MIB,
            max_inline_style_bytes: 64 * KIB,
            max_selector_complexity: 512,
            max_import_depth: 4,
            max_image_pixels: 4096 * 4096,
            max_total_image_pixels: 4 * 4096 * 4096,
            max_font_bytes: 8 * MIB,
            max_resource_bytes: 8 * MIB,
            max_total_resource_bytes: 64 * MIB,
            max_resource_requests: 512,
            max_data_url_bytes: 64 * KIB,
            max_recorded_errors: DEFAULT_RECORDED_ERRORS,
            max_css_input_bytes: 4 * MIB,
            max_css_nesting_depth: 32,
            max_css_rules: 50_000,
            max_css_rewrites: 100_000,
            max_selector_work: DEFAULT_SELECTOR_WORK,
            max_display_items: 1_000_000,
            max_display_payload: 4_000_000,
        }
    }
}

impl Limits {
    /// No limit at all. For documents the host wrote and ships itself.
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            max_text_bytes: usize::MAX,
            max_dom_depth: usize::MAX,
            max_node_count: usize::MAX,
            max_attributes_per_element: usize::MAX,
            max_table_columns: usize::MAX,
            max_stylesheet_bytes: usize::MAX,
            max_inline_style_bytes: usize::MAX,
            max_selector_complexity: usize::MAX,
            max_import_depth: usize::MAX,
            max_image_pixels: usize::MAX,
            max_total_image_pixels: usize::MAX,
            max_font_bytes: usize::MAX,
            max_resource_bytes: usize::MAX,
            max_total_resource_bytes: usize::MAX,
            max_resource_requests: usize::MAX,
            max_data_url_bytes: usize::MAX,
            max_recorded_errors: DEFAULT_RECORDED_ERRORS,
            max_css_input_bytes: usize::MAX,
            max_css_nesting_depth: usize::MAX,
            max_css_rules: usize::MAX,
            max_css_rewrites: usize::MAX,
            max_selector_work: usize::MAX,
            max_display_items: usize::MAX,
            max_display_payload: usize::MAX,
        }
    }

    /// Caps the HTML source size.
    #[must_use]
    pub const fn with_max_text_bytes(mut self, bytes: usize) -> Self {
        self.max_text_bytes = bytes;
        self
    }

    /// Caps the size of a loaded resource.
    #[must_use]
    pub const fn with_max_resource_bytes(mut self, bytes: usize) -> Self {
        self.max_resource_bytes = bytes;
        self
    }

    /// Sets one limit by kind.
    #[must_use]
    pub const fn with_limit(mut self, kind: LimitKind, value: usize) -> Self {
        *self.slot(kind) = value;
        self
    }

    /// The current value of one limit.
    #[must_use]
    pub const fn get(mut self, kind: LimitKind) -> usize {
        *self.slot(kind)
    }

    const fn slot(&mut self, kind: LimitKind) -> &mut usize {
        match kind {
            LimitKind::HtmlBytes => &mut self.max_text_bytes,
            LimitKind::DomDepth => &mut self.max_dom_depth,
            LimitKind::NodeCount => &mut self.max_node_count,
            LimitKind::AttributeCount => &mut self.max_attributes_per_element,
            LimitKind::TableColumns => &mut self.max_table_columns,
            LimitKind::StylesheetBytes => &mut self.max_stylesheet_bytes,
            LimitKind::InlineStyleBytes => &mut self.max_inline_style_bytes,
            LimitKind::SelectorComplexity => &mut self.max_selector_complexity,
            LimitKind::ImportDepth => &mut self.max_import_depth,
            LimitKind::ImagePixels => &mut self.max_image_pixels,
            LimitKind::TotalImagePixels => &mut self.max_total_image_pixels,
            LimitKind::FontBytes => &mut self.max_font_bytes,
            LimitKind::ResourceBytes => &mut self.max_resource_bytes,
            LimitKind::TotalResourceBytes => &mut self.max_total_resource_bytes,
            LimitKind::ResourceRequests => &mut self.max_resource_requests,
            LimitKind::DataUrlBytes => &mut self.max_data_url_bytes,
            LimitKind::CssInputBytes => &mut self.max_css_input_bytes,
            LimitKind::CssNestingDepth => &mut self.max_css_nesting_depth,
            LimitKind::CssRules => &mut self.max_css_rules,
            LimitKind::CssRewrites => &mut self.max_css_rewrites,
            LimitKind::SelectorWork => &mut self.max_selector_work,
            LimitKind::DisplayItems => &mut self.max_display_items,
            LimitKind::DisplayPayload => &mut self.max_display_payload,
        }
    }

    /// Text a caller hands to the engine (HTML, or text set through the mutation API) is held
    /// to the HTML size limit.
    pub(super) fn check_text(self, size: usize) -> Result<(), super::error::EngineError> {
        Ok(self.check(LimitKind::HtmlBytes, widen(size))?)
    }

    /// Fails when `observed` is over the limit for `kind`.
    pub(super) const fn check(self, kind: LimitKind, observed: u64) -> Result<(), Exceeded> {
        let max = self.get(kind) as u64;
        if observed > max {
            Err(Exceeded {
                limit: kind,
                observed,
                max,
            })
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_reads_and_writes_its_own_field() {
        let mut limits = Limits::default();
        for (i, kind) in LimitKind::ALL.into_iter().enumerate() {
            limits = limits.with_limit(kind, 1000 + i);
        }
        for (i, kind) in LimitKind::ALL.into_iter().enumerate() {
            assert_eq!(limits.get(kind), 1000 + i, "{kind}");
        }
    }

    #[test]
    fn check_passes_at_the_limit_and_fails_one_over() {
        let limits = Limits::default().with_limit(LimitKind::DomDepth, 8);
        assert_eq!(limits.check(LimitKind::DomDepth, 8), Ok(()));
        assert_eq!(
            limits.check(LimitKind::DomDepth, 9),
            Err(Exceeded {
                limit: LimitKind::DomDepth,
                observed: 9,
                max: 8
            })
        );
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = LimitKind::ALL.iter().map(|k| k.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), LimitKind::ALL.len());
    }
}
