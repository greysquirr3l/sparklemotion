//! Apply a document mutation: attributes, text, append, remove.

use crate::domain::ids::NodeId;

/// Attribute edits.
pub trait AttributeEdit {
    /// The adapter's typed failure.
    type Error;

    /// Sets an attribute.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing node or bad name.
    fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) -> Result<(), Self::Error>;

    /// Removes an attribute.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing node or bad name.
    fn remove_attribute(&mut self, node: NodeId, name: &str) -> Result<(), Self::Error>;
}

/// Tree edits.
pub trait TreeEdit {
    /// The adapter's typed failure.
    type Error;

    /// Replaces an element's children with text.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing node.
    fn set_text(&mut self, node: NodeId, text: &str) -> Result<(), Self::Error>;

    /// Appends an empty element and returns it.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing parent or bad tag.
    fn append_element(&mut self, parent: NodeId, tag: &str) -> Result<NodeId, Self::Error>;

    /// Removes a node and its subtree.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing node or the root.
    fn remove(&mut self, node: NodeId) -> Result<(), Self::Error>;
}

/// One change to a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    /// Set an attribute.
    SetAttribute {
        /// The element.
        node: NodeId,
        /// Attribute name.
        name: String,
        /// New value.
        value: String,
    },
    /// Remove an attribute.
    RemoveAttribute {
        /// The element.
        node: NodeId,
        /// Attribute name.
        name: String,
    },
    /// Replace the children with text.
    SetText {
        /// The element.
        node: NodeId,
        /// New text.
        text: String,
    },
    /// Append an empty element.
    Append {
        /// The parent.
        parent: NodeId,
        /// The tag name.
        tag: String,
    },
    /// Remove a node.
    Remove {
        /// The node.
        node: NodeId,
    },
}

/// Applies a mutation. Returns the new node for [`Mutation::Append`], `None` otherwise.
///
/// # Errors
///
/// Returns the adapter's error; the document is unchanged by a failed mutation.
///
/// ```
/// use sparklemotion::application::apply_mutation::{AttributeEdit, Mutation, TreeEdit, apply_mutation};
/// use sparklemotion::domain::ids::NodeId;
///
/// #[derive(Default)]
/// struct Doc(Vec<String>);
/// impl AttributeEdit for Doc {
///     type Error = ();
///     fn set_attribute(&mut self, node: NodeId, name: &str, value: &str) -> Result<(), ()> {
///         self.0.push(format!("{} {name}={value}", node.0));
///         Ok(())
///     }
///     fn remove_attribute(&mut self, _: NodeId, _: &str) -> Result<(), ()> {
///         Ok(())
///     }
/// }
/// impl TreeEdit for Doc {
///     type Error = ();
///     fn set_text(&mut self, _: NodeId, _: &str) -> Result<(), ()> {
///         Ok(())
///     }
///     fn append_element(&mut self, _: NodeId, _: &str) -> Result<NodeId, ()> {
///         Ok(NodeId(7))
///     }
///     fn remove(&mut self, _: NodeId) -> Result<(), ()> {
///         Ok(())
///     }
/// }
///
/// let mut doc = Doc::default();
/// let set = Mutation::SetAttribute { node: NodeId(1), name: "class".into(), value: "on".into() };
/// assert_eq!(apply_mutation(&mut doc, &set), Ok(None));
/// assert_eq!(doc.0, ["1 class=on"]);
/// let append = Mutation::Append { parent: NodeId(1), tag: "p".into() };
/// assert_eq!(apply_mutation(&mut doc, &append), Ok(Some(NodeId(7))));
/// ```
pub fn apply_mutation<D>(
    doc: &mut D,
    mutation: &Mutation,
) -> Result<Option<NodeId>, <D as AttributeEdit>::Error>
where
    D: AttributeEdit + TreeEdit<Error = <D as AttributeEdit>::Error>,
{
    match mutation {
        Mutation::SetAttribute { node, name, value } => {
            doc.set_attribute(*node, name, value).map(|()| None)
        }
        Mutation::RemoveAttribute { node, name } => {
            doc.remove_attribute(*node, name).map(|()| None)
        }
        Mutation::SetText { node, text } => doc.set_text(*node, text).map(|()| None),
        Mutation::Append { parent, tag } => doc.append_element(*parent, tag).map(Some),
        Mutation::Remove { node } => doc.remove(*node).map(|()| None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<String>);
    impl AttributeEdit for Fake {
        type Error = ();
        fn set_attribute(&mut self, n: NodeId, a: &str, v: &str) -> Result<(), ()> {
            self.0.push(format!("set {} {a}={v}", n.0));
            Ok(())
        }
        fn remove_attribute(&mut self, n: NodeId, a: &str) -> Result<(), ()> {
            self.0.push(format!("rm {} {a}", n.0));
            Ok(())
        }
    }
    impl TreeEdit for Fake {
        type Error = ();
        fn set_text(&mut self, n: NodeId, t: &str) -> Result<(), ()> {
            self.0.push(format!("text {} {t}", n.0));
            Ok(())
        }
        fn append_element(&mut self, p: NodeId, t: &str) -> Result<NodeId, ()> {
            self.0.push(format!("append {} {t}", p.0));
            Ok(NodeId(99))
        }
        fn remove(&mut self, n: NodeId) -> Result<(), ()> {
            self.0.push(format!("remove {}", n.0));
            Err(())
        }
    }

    #[test]
    fn each_mutation_reaches_its_port() {
        let mut f = Fake::default();
        let n = NodeId(1);
        let steps = [
            Mutation::SetAttribute {
                node: n,
                name: "a".into(),
                value: "1".into(),
            },
            Mutation::RemoveAttribute {
                node: n,
                name: "a".into(),
            },
            Mutation::SetText {
                node: n,
                text: "t".into(),
            },
        ];
        for m in &steps {
            assert_eq!(apply_mutation(&mut f, m), Ok(None));
        }
        let appended = apply_mutation(
            &mut f,
            &Mutation::Append {
                parent: n,
                tag: "p".into(),
            },
        );
        assert_eq!(appended, Ok(Some(NodeId(99))));
        assert_eq!(
            apply_mutation(&mut f, &Mutation::Remove { node: n }),
            Err(())
        );
        assert_eq!(f.0.len(), 5);
    }
}
