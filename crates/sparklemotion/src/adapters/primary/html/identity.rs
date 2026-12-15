//! Constructors for [`NamespaceElement`]: explicit keys and source-derived scopes.

use std::panic::Location;

use gpui::{ElementId, IntoElement};

use super::NamespaceElement;

/// Wraps `element` in a namespace identified by `key`. Any `IntoElement` value
/// works, so components such as a `RenderOnce` button can be keyed too.
///
/// This is what `key={..}` on an `html!` tag lowers to. Use distinct keys for
/// repeated instances produced at one call site.
///
/// ```
/// use gpui::{Element, ElementId, div};
/// use sparklemotion::adapters::primary::html::keyed;
///
/// let row = keyed("row-1", div());
/// assert_eq!(row.id(), Some(ElementId::from("row-1")));
/// ```
pub fn keyed<K, E>(key: K, element: E) -> NamespaceElement<E::Element>
where
    K: Into<ElementId>,
    E: IntoElement,
{
    NamespaceElement::new(key.into(), element.into_element())
}

/// Wraps `element` in a namespace derived from the caller's source location.
///
/// An unkeyed dynamic tag (`<@{expr}>`) in `html!` lowers to this. Two
/// distinct tags never collide; repeated instances from the same call site
/// still need explicit keys.
///
/// ```
/// use gpui::{Element, div};
/// use sparklemotion::adapters::primary::html::scoped;
///
/// let first = scoped(div());
/// let second = scoped(div());
/// assert_ne!(first.id(), second.id());
/// ```
#[track_caller]
pub fn scoped<E: IntoElement>(element: E) -> NamespaceElement<E::Element> {
    NamespaceElement::new(
        ElementId::CodeLocation(*Location::caller()),
        element.into_element(),
    )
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
