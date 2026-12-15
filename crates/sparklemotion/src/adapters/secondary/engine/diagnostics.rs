//! Failures Blitz drops without saying so.
//!
//! When an image's bytes arrive but the decoder rejects them, Blitz discards the error and
//! the `<img>` just has no pixels. The provider knows which URLs it delivered, so after a
//! resolve an `<img>` that was delivered and still has no image data is reported once as
//! [`LoadError::Undecodable`](super::LoadError::Undecodable). Decode failures of CSS
//! background images and of fonts the header check passed are not visible this way.

use std::sync::PoisonError;

use blitz_dom::local_name;

use super::document::EngineDocument;

impl EngineDocument {
    /// Reports `<img>` elements whose bytes loaded but did not decode. Call after a resolve,
    /// when Blitz has processed the load events.
    pub(super) fn report_undecoded_images(&self) {
        let Ok(Ok(images)) = self.guard("resolve", |doc| doc.query_selector_all("img")) else {
            return;
        };
        let mut log = self.errors.lock().unwrap_or_else(PoisonError::into_inner);
        for id in images {
            let Some(node) = self.doc.get_node(id) else {
                continue;
            };
            let Some(src) = node.attr(local_name!("src")).filter(|s| !s.is_empty()) else {
                continue;
            };
            let Ok(url) = self.base.join(src) else {
                continue;
            };
            let has_pixels = node
                .element_data()
                .is_some_and(|e| e.image_data().is_some());
            if !has_pixels && log.was_delivered(url.as_str()) {
                log.note_undecodable_image(url.as_str());
            }
        }
    }
}
