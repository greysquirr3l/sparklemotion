//! Runtime support for the `html!` macro in native mode.
//!
//! The macro expands to plain GPUI builder calls plus two helpers from this
//! module: [`keyed`] and [`scoped`], both returning a [`NamespaceElement`].

mod identity;
mod namespace;

pub use identity::{keyed, scoped};
pub use namespace::NamespaceElement;

/// GPUI as seen by generated code, so the expansion works even when a crate
/// renames its own `gpui` dependency.
#[doc(hidden)]
pub use gpui as __gpui;

/// Builds a GPUI element tree from HTML-like syntax (native mode).
///
/// `html!` lowers to GPUI's fluent builder calls. There is no virtual DOM and
/// no runtime beyond two small identity helpers. The root keeps its concrete
/// GPUI type, so `html! { <div /> }` is a `Div`.
///
/// # Tags
///
/// - `<div>` becomes `div()`.
/// - `<svg path="..">` becomes `svg()`; it is a leaf.
/// - `<img source={v}>` becomes `img(v)`; it is a leaf and `source` is required.
/// - `<text>"literal"</text>` or `<text>{expr}</text>` becomes a `text!` element.
/// - `<@{expr}>children</@>` or `<@{expr} />` embeds an existing GPUI value.
///
/// ```
/// use gpui::prelude::*;
/// use sparklemotion::html;
///
/// let card = html! {
///     <div flex flex_col gap_2>
///         <text>"Title"</text>
///         <img source={"logo.png"} size_4 />
///     </div>
/// };
/// # let _ = card;
/// ```
///
/// # Attributes
///
/// Attributes become method calls in source order. A bare name calls a method
/// with no arguments, `name={v}` calls it with one, and `name(a, b)` passes
/// the arguments through. No method registry exists: rustc resolves each call.
/// Methods that only exist on the concrete element go before `id`; methods of
/// `StatefulInteractiveElement`, such as `on_click`, go after it.
///
/// ```
/// use gpui::prelude::*;
/// use sparklemotion::html;
///
/// let button = html! {
///     <div flex p_2 id={"save"} on_click(|_event, _window, _cx| {})>
///         "Save"
///     </div>
/// };
/// # let _ = button;
/// ```
///
/// `class` and `style` are compile errors: GPUI has no CSS.
///
/// # Children
///
/// A bare string literal becomes accessible text with a source-derived id. A
/// braced expression can be anything that implements `IntoElement`.
/// `{if ..}` and `{if let ..}` need an `else` branch, and
/// `{for pat in iter { .. }}` repeats its children.
///
/// ```
/// use gpui::prelude::*;
/// use sparklemotion::html;
///
/// let names = ["Ada", "Grace"];
/// let signed_in = true;
/// let list = html! {
///     <div flex_col>
///         {if signed_in { <text>"Welcome"</text> } else { "Sign in" }}
///         {for name in names { <div key={name}>{name}</div> }}
///     </div>
/// };
/// # let _ = list;
/// ```
///
/// # Identity
///
/// `key={v}` wraps the element in a [`NamespaceElement`], a structural id with
/// no hitbox or focus behaviour. An unkeyed dynamic tag gets a scope derived
/// from its source location. Repeated instances from one call site still need
/// explicit keys.
///
/// ```
/// use gpui::{Element, ElementId, div};
/// use sparklemotion::html;
///
/// let row = html! { <@{div()} key={"row-1"} /> };
/// assert_eq!(row.id(), Some(ElementId::from("row-1")));
/// ```
pub use sparklemotion_macros::html;
