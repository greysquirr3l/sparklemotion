//! Slots: `<gpui-view name="..">` boxes that native views paint into.
//!
//! The user-agent sheet makes a `<gpui-view>` a block (`shim.rs`). A view that reports a size
//! gets it through a generated stylesheet of zero-specificity rules, so the size acts like an
//! intrinsic one: any author rule that sizes the box (a grid track, `width: 100%`) wins.

use std::collections::BTreeMap;

use crate::domain::ids::NodeId;
use crate::domain::slot::SlotName;

use super::document::EngineDocument;
use super::error::EngineError;

/// The largest side a view may report, in CSS pixels.
const MAX_SIDE: f32 = 100_000.0;

/// The sizes views reported, and the `<style>` element that holds them.
#[derive(Debug, Default)]
pub(super) struct SlotSizes {
    sizes: BTreeMap<SlotName, (f32, f32)>,
    sheet: Option<NodeId>,
}

impl SlotSizes {
    fn css(&self) -> String {
        let mut css = String::new();
        for (name, (width, height)) in &self.sizes {
            // A slot name is letters, digits and `-_.:`, so it needs no escaping in a string.
            css.push_str(":where(gpui-view[name=\"");
            css.push_str(name.as_str());
            css.push_str("\"]){width:");
            css.push_str(&width.to_string());
            css.push_str("px;height:");
            css.push_str(&height.to_string());
            css.push_str("px}");
        }
        css
    }
}

const fn side(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, MAX_SIDE)
    } else {
        0.0
    }
}

impl EngineDocument {
    /// Sets the size the `<gpui-view>` boxes named `slot` take when CSS does not size them, or
    /// clears it with `None`. Author CSS that sizes the box still wins.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a stylesheet the engine refuses (a document limit).
    pub fn set_slot_size(
        &mut self,
        slot: &SlotName,
        size: Option<(f32, f32)>,
    ) -> Result<(), EngineError> {
        let next = size.map(|(w, h)| (side(w), side(h)));
        if self.slots.sizes.get(slot).copied() == next {
            return Ok(());
        }
        match next {
            Some(size) => {
                self.slots.sizes.insert(slot.clone(), size);
            }
            None => {
                self.slots.sizes.remove(slot);
            }
        }
        let css = self.slots.css();
        if let Some(sheet) = self.slots.sheet {
            self.set_text(sheet, &css)
        } else {
            self.slots.sheet = Some(self.add_stylesheet(&css)?);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::secondary::engine::EngineOptions;

    fn size_of(doc: &EngineDocument, id: &str) -> (f32, f32) {
        let node = doc.element_by_id(id).expect("exists");
        let rect = doc.rect_of(node).expect("laid out");
        (rect.size.width.0, rect.size.height.0)
    }

    #[test]
    fn slots_take_the_size_their_view_reports_unless_css_sizes_them() {
        let mut doc = EngineDocument::from_html(
            "<body style='margin:0'><gpui-view id=a name=a><p>fallback</p></gpui-view>\
             <gpui-view id=b name=b style='width:50px'></gpui-view></body>",
            EngineOptions::default(),
        )
        .expect("parses");
        doc.resolve(0.0).expect("resolves");
        assert_eq!(
            size_of(&doc, "a"),
            (800.0, 0.0),
            "a block with hidden children"
        );
        let (a, b) = (
            SlotName::new("a").expect("valid"),
            SlotName::new("b").expect("valid"),
        );
        doc.set_slot_size(&a, Some((120.0, 40.0))).expect("sets");
        doc.set_slot_size(&b, Some((120.0, 40.0))).expect("sets");
        doc.resolve(0.0).expect("resolves");
        assert_eq!(size_of(&doc, "a"), (120.0, 40.0));
        assert_eq!(size_of(&doc, "b"), (50.0, 40.0), "author CSS wins");
        doc.set_slot_size(&a, None).expect("clears");
        doc.set_slot_size(&b, Some((f32::NAN, 1e9))).expect("sets");
        doc.resolve(0.0).expect("resolves");
        assert_eq!(size_of(&doc, "a"), (800.0, 0.0));
        assert_eq!(size_of(&doc, "b"), (50.0, MAX_SIDE));
    }
}
