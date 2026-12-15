//! Slots: boxes a document reserves for native views, after `WebRender`'s iframe item (a
//! rectangle plus the id of content that arrives separately).
//!
//! A `<gpui-view name="..">` element is laid out by CSS like any other box, and the display
//! list carries a [`SlotItem`] at its place in paint order. The backend paints the view mounted
//! under that name there, so content later in the list paints above it.

use std::fmt;
use std::sync::Arc;

use super::geometry::Rect;
use super::ids::NodeId;

/// The longest slot name, in bytes.
pub const MAX_SLOT_NAME: usize = 128;

/// The name a `<gpui-view>` gives its slot: 1 to 128 ASCII letters, digits, `-`, `_`, `.` or
/// `:`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(try_from = "String", into = "String"))]
pub struct SlotName(Arc<str>);

/// A slot name that breaks the rules of [`SlotName`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("slot name {0:?} is not 1 to 128 ASCII letters, digits, `-`, `_`, `.` or `:`")]
pub struct InvalidSlotName(pub String);

impl SlotName {
    /// Checks a slot name.
    ///
    /// ```
    /// use sparklemotion::domain::slot::SlotName;
    ///
    /// assert!(SlotName::new("editor").is_ok());
    /// assert!(SlotName::new("main-panel.2").is_ok());
    /// assert!(SlotName::new("").is_err());
    /// assert!(SlotName::new("has space").is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`InvalidSlotName`] for an empty or too long name, or one with another character.
    pub fn new(name: &str) -> Result<Self, InvalidSlotName> {
        let ok = !name.is_empty()
            && name.len() <= MAX_SLOT_NAME
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'));
        if ok {
            Ok(Self(Arc::from(name)))
        } else {
            Err(InvalidSlotName(name.to_owned()))
        }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SlotName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for SlotName {
    type Error = InvalidSlotName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(&name)
    }
}

impl From<SlotName> for String {
    fn from(name: SlotName) -> Self {
        name.0.as_ref().to_owned()
    }
}

/// A box where a native view paints, at its place in paint order.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SlotItem {
    /// The `<gpui-view>` element.
    pub node: NodeId,
    /// Its content box.
    pub rect: Rect,
    /// The slot's name, which the view is mounted under.
    pub slot: SlotName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_held_to_their_rules() {
        assert!(SlotName::new(&"a".repeat(MAX_SLOT_NAME)).is_ok());
        assert!(SlotName::new(&"a".repeat(MAX_SLOT_NAME + 1)).is_err());
        assert!(SlotName::new("ns:view_1").is_ok());
        assert!(SlotName::new("ünïcode").is_err());
        assert_eq!(
            SlotName::new("editor").map(|n| n.to_string()),
            Ok("editor".to_owned())
        );
    }
}
