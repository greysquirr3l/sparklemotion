//! Typed failures of the engine adapter. Each variant carries the node, name, or resource
//! involved, so a caller can report it without parsing a message.

use crate::domain::element_state::ElementState;
use crate::domain::ids::NodeId;

use super::limits::{Exceeded, LimitKind};
use super::loader::LoadError;

impl From<Exceeded> for EngineError {
    fn from(e: Exceeded) -> Self {
        Self::LimitExceeded {
            limit: e.limit,
            observed: e.observed,
            max: e.max,
        }
    }
}

/// What kind of name failed validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameKind {
    /// An HTML element name.
    Tag,
    /// An attribute name.
    Attribute,
    /// A class token.
    Class,
    /// A `--custom-property` name.
    CustomProperty,
    /// A CSS property name.
    Property,
}

impl std::fmt::Display for NameKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Tag => "element",
            Self::Attribute => "attribute",
            Self::Class => "class",
            Self::CustomProperty => "custom property",
            Self::Property => "property",
        })
    }
}

/// Why an engine call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    /// The base URL does not parse as an absolute URL.
    #[error("base URL {url:?} is not an absolute URL")]
    InvalidBaseUrl {
        /// The text that failed to parse.
        url: String,
    },
    /// The node id does not name a live node of this document.
    #[error("node {0:?} is not in the document")]
    NodeNotFound(NodeId),
    /// The operation needs an element and the node is something else.
    #[error("node {0:?} is not an element")]
    NotAnElement(NodeId),
    /// The document node and the root element cannot be removed.
    #[error("node {0:?} is the document root and cannot be removed")]
    RootNode(NodeId),
    /// The operation needs another kind of element: a popover, a `<dialog>`.
    #[error("node {node:?} is not {expected}")]
    WrongElement {
        /// The element.
        node: NodeId,
        /// What it should have been.
        expected: &'static str,
    },
    /// A node to insert before is not a child of the parent named with it.
    #[error("node {node:?} is not a child of {parent:?}")]
    NotAChild {
        /// The node to insert before.
        node: NodeId,
        /// The parent.
        parent: NodeId,
    },
    /// The selector does not parse.
    #[error("selector {selector:?} does not parse")]
    InvalidSelector {
        /// The selector text.
        selector: String,
    },
    /// A name is not valid for its kind.
    #[error("{name:?} is not a valid {kind} name")]
    InvalidName {
        /// What the name was for.
        kind: NameKind,
        /// The rejected text.
        name: String,
    },
    /// The engine rejected a CSS declaration.
    #[error("node {node:?}: {property}: {value:?} is not a valid declaration")]
    InvalidDeclaration {
        /// The element the declaration was for.
        node: NodeId,
        /// The property name.
        property: String,
        /// The rejected value.
        value: String,
    },
    /// The element cannot be in the requested state, for example a `<div>` that is disabled.
    #[error("node {node:?} cannot be {}", state.pseudo_class())]
    StateNotApplicable {
        /// The element.
        node: NodeId,
        /// The requested state.
        state: ElementState,
    },
    /// The document or stylesheet crosses a configured limit. `observed` is the value when the
    /// check stopped, which is `max + 1` for counts: the engine stops at the first crossing
    /// and does not measure the rest.
    #[error("{limit}: {observed} is over the limit of {max}")]
    LimitExceeded {
        /// The limit that tripped.
        limit: LimitKind,
        /// The value when the check stopped.
        observed: u64,
        /// The configured limit.
        max: u64,
    },
    /// A URL in an attribute does not resolve against the document's base URL. Blitz panics on
    /// such a value, so the engine refuses it. Parsing a document does not return this: the
    /// attribute is dropped and the failure is reported through `take_resource_errors`.
    #[error("{attribute}={url:?} cannot be resolved against the document's base URL")]
    UnresolvableUrl {
        /// The attribute that held the URL.
        attribute: String,
        /// The value, cut short when very long.
        url: String,
    },
    /// Blitz, Stylo, Parley, or Taffy panicked. The panic was caught at the engine boundary.
    /// For a stateful call the document is now poisoned: every later call returns
    /// [`EngineError::Poisoned`]. See `docs/security.md` for what is and is not contained.
    #[error("the engine panicked during {stage}: {message}")]
    EnginePanic {
        /// The call that panicked (`"parse"`, `"resolve"`, `"set_attribute"`, ...).
        stage: &'static str,
        /// The panic message, cut short.
        message: String,
    },
    /// An earlier call panicked inside the engine, so this document is no longer used.
    #[error("the document is poisoned: the engine panicked earlier during {stage}")]
    Poisoned {
        /// The call that panicked first.
        stage: &'static str,
    },
    /// A geometry query was made after the tree changed and before [`resolve`] ran. Layout is
    /// stale then, and Blitz panics when asked for a box of a node it no longer lays out, so the
    /// engine refuses the query and leaves the document usable. Call `resolve` and ask again.
    ///
    /// [`resolve`]: super::EngineDocument::resolve
    #[error("{operation} needs layout, which is stale after a change to the tree: resolve first")]
    NeedsResolve {
        /// The query that was refused.
        operation: &'static str,
    },
    /// A resource could not be loaded.
    #[error(transparent)]
    Resource(#[from] LoadError),
}
