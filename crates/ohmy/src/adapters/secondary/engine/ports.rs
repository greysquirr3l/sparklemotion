//! The engine adapter's side of the application handlers' port traits.

use crate::application::apply_mutation::{AttributeEdit, TreeEdit};
use crate::application::build_display_list::DisplayListSource;
use crate::application::build_frame::FrameSource;
use crate::application::hit_test::NodeLookup;
use crate::application::load_document::{DocumentParser, StylesheetSink};
use crate::application::present_frame::FrameEngine;
use crate::application::set_environment::EnvironmentSink;
use crate::domain::build_report::DisplayListBuild;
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

impl FrameSource for EngineDocument {
    type Error = EngineError;

    fn set_media(&mut self, media: MediaFeatures) -> Result<(), EngineError> {
        Self::set_media(self, media)
    }

    fn resolve(&mut self, now_seconds: f64) -> Result<(), EngineError> {
        Self::resolve(self, now_seconds)
    }

    fn layout_snapshot(&self) -> Result<LayoutSnapshot, EngineError> {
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

    fn node_at_point(&self, point: Point) -> Result<Option<NodeId>, EngineError> {
        Self::node_at_point(self, point)
    }

    fn matches(&self, node: NodeId, selector: &str) -> Result<bool, EngineError> {
        Self::matches(self, node, selector)
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        self.parent_element(node)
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

impl DisplayListSource for EngineDocument {
    type Error = EngineError;

    fn build_display_list(&self) -> Result<DisplayListBuild, EngineError> {
        Self::build_display_list(self)
    }
}

impl FrameEngine for EngineDocument {
    type Error = EngineError;

    fn set_media(&mut self, media: MediaFeatures) -> Result<(), EngineError> {
        Self::set_media(self, media)
    }

    fn resolve(&mut self, now_seconds: f64) -> Result<bool, EngineError> {
        Self::resolve(self, now_seconds)?;
        Ok(self.is_animating() || self.has_pending_resources())
    }

    fn build_display_list(&self) -> Result<DisplayListBuild, EngineError> {
        Self::build_display_list(self)
    }
}
