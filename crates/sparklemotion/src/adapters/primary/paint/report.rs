//! What the painter had to approximate or leave out, reported once per kind.

use std::collections::HashSet;

use crate::domain::classifier::RasterReason;
use crate::domain::ids::NodeId;

/// A kind of loss the painter can report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DegradedKind {
    /// GPUI could not draw something natively and no raster port was attached, so the painter
    /// drew the nearest native approximation.
    Approximated(RasterReason),
    /// A raster port was attached but produced nothing, so the part was not drawn.
    RasterFailed(RasterReason),
    /// An item names a font or image the resource table does not hold. Nothing was drawn.
    MissingResource,
    /// An image's bytes could not be decoded. Nothing was drawn.
    UndecodableImage,
    /// A font could not be found in GPUI's text system under the family name the face declares,
    /// even after registering its bytes. The run was not drawn.
    UnresolvedFont,
    /// GPUI's text system could not load the face (a face with no Latin `m`, such as an Arabic
    /// one, is skipped as a primary font), so the run was drawn from the face's outlines as
    /// vector paths: the same glyphs, without hinting or subpixel glyph variants.
    FontDrawnAsOutlines,
    /// GPUI refused to draw a glyph or an image (a glyph id the font does not have, an atlas
    /// allocation that failed). That glyph or image was not drawn.
    PaintFailed,
    /// A run asks for synthetic bold or oblique, which GPUI's glyph painting cannot apply. The
    /// glyphs were drawn without it.
    FontSynthesisDropped,
    /// A run asks for variable-font axis values, which GPUI's glyph painting cannot apply. The
    /// glyphs were drawn at the font's default instance.
    FontVariationsDropped,
}

impl DegradedKind {
    /// A short, stable name for logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Approximated(_) => "approximated",
            Self::RasterFailed(_) => "raster-failed",
            Self::MissingResource => "missing-resource",
            Self::UndecodableImage => "undecodable-image",
            Self::UnresolvedFont => "unresolved-font",
            Self::FontDrawnAsOutlines => "font-drawn-as-outlines",
            Self::PaintFailed => "paint-failed",
            Self::FontSynthesisDropped => "font-synthesis-dropped",
            Self::FontVariationsDropped => "font-variations-dropped",
        }
    }
}

/// The first occurrence of a kind of loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Degraded {
    /// The node whose item first showed the loss.
    pub node: NodeId,
    /// What was lost.
    pub kind: DegradedKind,
}

/// Collects losses, keeping only the first of each kind for the painter's lifetime, so a host
/// that logs every entry logs each kind once.
#[derive(Debug, Default)]
pub(super) struct Report {
    seen: HashSet<DegradedKind>,
    pending: Vec<Degraded>,
}

impl Report {
    /// Records a loss. Later losses of a kind already seen are dropped.
    pub(super) fn note(&mut self, node: NodeId, kind: DegradedKind) {
        if self.seen.insert(kind) {
            self.pending.push(Degraded { node, kind });
        }
    }

    /// The losses recorded since the last call, in the order they first happened.
    pub(super) fn take(&mut self) -> Vec<Degraded> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_is_reported_once_across_takes() {
        let mut report = Report::default();
        let blur = DegradedKind::Approximated(RasterReason::Filter);
        report.note(NodeId(1), blur);
        report.note(NodeId(2), blur);
        report.note(NodeId(3), DegradedKind::MissingResource);
        assert_eq!(
            report.take(),
            vec![
                Degraded {
                    node: NodeId(1),
                    kind: blur
                },
                Degraded {
                    node: NodeId(3),
                    kind: DegradedKind::MissingResource
                },
            ]
        );
        report.note(NodeId(4), blur);
        assert_eq!(report.take(), Vec::new());
        assert_eq!(DegradedKind::PaintFailed.name(), "paint-failed");
    }
}
