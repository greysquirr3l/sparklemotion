//! The engine adapter's side of the application handlers' port traits.

use crate::application::apply_mutation::{AttributeEdit, TreeEdit};
use crate::application::build_frame::FrameSource;
use crate::application::hit_test::NodeLookup;
use crate::application::load_document::{DocumentParser, RootLookup, StylesheetSink};
use crate::application::set_environment::EnvironmentSink;
use crate::domain::element_state::ElementState;
use crate::domain::geometry::Point;
use crate::domain::ids::NodeId;
use crate::domain::layout_snapshot::LayoutSnapshot;
use crate::domain::viewport::MediaFeatures;

use super::document::{EngineDocument, EngineParser};
use super::error::EngineError;

impl DocumentParser for EngineParser {
    type Document = EngineDocument;
    type Error = EngineError;

    fn parse(&self, html: &str, base_url: Option<&str>) -> Result<EngineDocument, EngineError> {
        Self::parse(self, html, base_url)
    }
}

impl StylesheetSink for EngineDocument {
    type Error = EngineError;

    fn add_stylesheet(&mut self, css: &str) -> Result<(), EngineError> {
        Self::add_stylesheet(self, css).map(drop)
    }
}

impl RootLookup for EngineDocument {
    fn root(&self) -> Option<NodeId> {
        Self::root(self)
    }
}

impl FrameSource for EngineDocument {
    fn set_media(&mut self, media: MediaFeatures) {
        Self::set_media(self, media);
    }

    fn resolve(&mut self, now_seconds: f64) {
        Self::resolve(self, now_seconds);
    }

    fn layout_snapshot(&self) -> LayoutSnapshot {
        Self::layout_snapshot(self)
    }
}

impl AttributeEdit for EngineDocument {
    type Error = EngineError;

    fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) -> Result<(), EngineError> {
        Self::set_attribute(self, node, name, value)
    }

    fn remove_attribute(&mut self, node: NodeId, name: &str) -> Result<(), EngineError> {
        Self::remove_attribute(self, node, name)
    }
}

impl TreeEdit for EngineDocument {
    type Error = EngineError;

    fn set_text(&mut self, node: NodeId, text: &str) -> Result<(), EngineError> {
        Self::set_text(self, node, text)
    }

    fn append_element(&mut self, parent: NodeId, tag: &str) -> Result<NodeId, EngineError> {
        Self::append_element(self, parent, tag)
    }

    fn remove(&mut self, node: NodeId) -> Result<(), EngineError> {
        Self::remove(self, node)
    }
}

impl NodeLookup for EngineDocument {
    type Error = EngineError;

    fn node_at_point(&self, point: Point) -> Option<NodeId> {
        Self::node_at_point(self, point)
    }

    fn query_selector(&self, selector: &str) -> Result<Option<NodeId>, EngineError> {
        Self::query_selector(self, selector)
    }
}

impl EnvironmentSink for EngineDocument {
    type Error = EngineError;

    fn set_state(
        &mut self,
        node: NodeId,
        state: ElementState,
        on: bool,
    ) -> Result<(), EngineError> {
        Self::set_state(self, node, state, on)
    }

    fn set_custom_property(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> Result<(), EngineError> {
        Self::set_custom_property(self, node, name, value)
    }
}
