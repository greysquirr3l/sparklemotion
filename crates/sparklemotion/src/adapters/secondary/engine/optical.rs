//! `font-optical-sizing`, mirrored from Stylo's cascade to an attribute the optical-size rule
//! reads.
//!
//! Blitz builds Parley's text style from `font-variation-settings` only, so the user-agent rule
//! from [`optical_sizing_css`](crate::adapters::secondary::css_shim::optical_sizing_css) puts an
//! `opsz` entry at the font size into every element's settings. Whether an element wants it is
//! its computed `font-optical-sizing`, which Stylo cascades in full (`var()`, the `font`
//! shorthand's reset, inline styles), so the engine reads it back rather than the shim guessing
//! it from the source. An element whose value differs from its parent's gets
//! `data-sparklemotion-opsz="auto"` or `"none"`; the others inherit the entry. Only documents whose CSS
//! uses the property pay for the pass.

use std::collections::HashMap;

use blitz_dom::{LocalName, QualName, ns};

use crate::adapters::secondary::css_shim::{OPTICAL_ATTRIBUTE, ShimFeature};
use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;

/// The initial value, which the root's parent stands for.
const AUTO: &str = "auto";

impl EngineDocument {
    /// Brings every element's mirror attribute in line with its computed
    /// `font-optical-sizing`. True when one changed, so the caller cascades again.
    pub(super) fn mirror_optical_sizing(&mut self) -> Result<bool, EngineError> {
        if !self.wants_optical_sizing() {
            return Ok(false);
        }
        // Tree order, so a parent's value is known before its children ask for it.
        let elements = self.query_selector_all("*")?;
        let mut computed: HashMap<NodeId, String> = HashMap::with_capacity(elements.len());
        let mut changed = false;
        for node in elements {
            let own = match self.computed_style(node, "font-optical-sizing") {
                Ok(value) => value,
                // An element Stylo has not styled is not laid out either; it has no text to size.
                Err(EngineError::NeedsResolve { operation: _ }) => continue,
                Err(other) => return Err(other),
            };
            let parent = self
                .parent_element(node)
                .and_then(|p| computed.get(&p))
                .map_or(AUTO, String::as_str);
            let want = (own != parent).then(|| own.clone());
            if self.attribute(node, OPTICAL_ATTRIBUTE)? != want {
                self.write_optical_mirror(node, want.as_deref())?;
                changed = true;
            }
            computed.insert(node, own);
        }
        Ok(changed)
    }

    fn write_optical_mirror(
        &mut self,
        node: NodeId,
        value: Option<&str>,
    ) -> Result<(), EngineError> {
        let name = QualName::new(None, ns!(), LocalName::from(OPTICAL_ATTRIBUTE));
        self.guard_mut("mirror_optical_sizing", |doc| {
            let mut edit = doc.mutate();
            match value {
                Some(value) => edit.set_attribute(blitz_id(node), name, value),
                None => edit.clear_attribute(blitz_id(node), name),
            }
        })
    }

    /// Notes that an inline style set `font-optical-sizing`, so the mirror pass runs.
    pub(super) const fn note_optical_sizing(&mut self) {
        if let Some(state) = self.shim.as_mut() {
            state.features.insert(ShimFeature::OpticalSizing);
        }
    }
}
