//! Constructors for [`NamespaceElement`]: explicit keys and source-derived scopes.

use std::panic::Location;

use gpui::{Element, ElementId};

use super::NamespaceElement;

/// Wraps `element` in a namespace identified by `key`.
///
/// This is what `key={..}` on an `html!` tag lowers to. Use distinct keys for
/// repeated instances produced at one call site.
///
/// ```
/// use gpui::{Element, ElementId, div};
/// use ohmy::adapters::primary::html::keyed;
///
/// let row = keyed("row-1", div());
/// assert_eq!(row.id(), Some(ElementId::from("row-1")));
/// ```
pub fn keyed<K, E>(key: K, element: E) -> NamespaceElement<E>
where
    K: Into<ElementId>,
    E: Element,
{
    NamespaceElement::new(key.into(), element)
}

/// Wraps `element` in a namespace derived from the caller's source location.
///
/// An unkeyed dynamic tag (`<@{expr}>`) in `html!` lowers to this. Two
/// distinct tags never collide; repeated instances from the same call site
/// still need explicit keys.
///
/// ```
/// use gpui::{Element, div};
/// use ohmy::adapters::primary::html::scoped;
///
/// let first = scoped(div());
/// let second = scoped(div());
/// assert_ne!(first.id(), second.id());
/// ```
#[track_caller]
pub const fn scoped<E: Element>(element: E) -> NamespaceElement<E> {
    NamespaceElement::new(ElementId::CodeLocation(*Location::caller()), element)
}

#[cfg(test)]
mod tests {
    use gpui::{Element, ElementId, div};

    use super::{keyed, scoped};

    #[test]
    fn html_keyed_reports_its_key() {
        assert_eq!(keyed(3_u64, div()).id(), Some(ElementId::Integer(3)));
    }

    #[test]
    fn html_scoped_differs_per_call_site() {
        let first = scoped(div());
        let second = scoped(div());
        assert!(first.id().is_some());
        assert_ne!(first.id(), second.id());
    }
}
