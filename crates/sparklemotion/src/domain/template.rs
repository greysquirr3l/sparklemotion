//! Document templates: the tree `html_document!` evaluates to.
//!
//! A template is the content of a document's `<body>` as plain data: elements with their
//! attributes, text, and fragments that stand for an `if` branch or a `for` loop. Evaluating
//! the macro again with new values gives a new tree; the application layer compares the two and
//! patches only what changed.
//!
//! Event handlers are a type parameter, so this module holds no closures of a particular UI
//! toolkit: the GPUI adapter fills `H` with its own handler type.

use std::borrow::Cow;

/// Text owned or borrowed from the program for its whole run.
pub type Text = Cow<'static, str>;

/// The events a template element can listen to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Listen {
    /// `on:click`: a press and release on the element.
    Click,
    /// `on:submit`: a form is submitted.
    Submit,
    /// `on:input`: a form control's value changes while the user edits it.
    Input,
    /// `on:change`: a form control's value is committed.
    Change,
    /// `on:dragstart`: a drag starts on a `draggable` element.
    DragStart,
    /// `on:dragover`: a drag moves onto the element.
    DragOver,
    /// `on:drop`: something is dropped on the element.
    Drop,
}

impl Listen {
    /// The event for an `on:name` attribute, from the name after `on:`.
    ///
    /// ```
    /// use sparklemotion::domain::template::Listen;
    ///
    /// assert_eq!(Listen::from_name("click"), Some(Listen::Click));
    /// assert_eq!(Listen::from_name("hover"), None);
    /// ```
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "click" => Self::Click,
            "submit" => Self::Submit,
            "input" => Self::Input,
            "change" => Self::Change,
            "dragstart" => Self::DragStart,
            "dragover" => Self::DragOver,
            "drop" => Self::Drop,
            _ => return None,
        })
    }
}

/// One node of a template.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateNode<H, V = ()> {
    /// An element.
    Element(TemplateElement<H, V>),
    /// Text. Adjacent text nodes become one text node in the document, as they would in parsed
    /// HTML; empty text makes no node.
    Text(Text),
    /// A run of nodes that comes and goes as a unit: an `if` branch, a `for` loop, or one pass
    /// of a loop.
    Fragment(Fragment<H, V>),
}

/// A run of nodes that comes and goes as a unit.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment<H, V = ()> {
    /// Which branch produced the run. Runs with different tags are never patched into each
    /// other: the old one is removed and the new one inserted.
    pub tag: u32,
    /// The key of one pass of a keyed `for` loop. When every run in a list has a key, runs
    /// are matched by key and moved, not rewritten, when the list is reordered.
    pub key: Option<Text>,
    /// The nodes.
    pub children: Vec<TemplateNode<H, V>>,
}

/// An element of a template.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateElement<H, V = ()> {
    /// The tag name, in lower case.
    pub tag: Text,
    /// The attributes in source order, each name once.
    pub attributes: Vec<(Text, Text)>,
    /// The handlers, called when the event reaches this element.
    pub listeners: Vec<(Listen, H)>,
    /// The children.
    pub children: Vec<TemplateNode<H, V>>,
    /// A native view the element is a slot for (a `<gpui-view>` made by `<@{view}>`).
    pub view: Option<V>,
}

impl<H, V> TemplateElement<H, V> {
    /// An element with no attributes, handlers or children.
    ///
    /// ```
    /// use sparklemotion::domain::template::TemplateElement;
    ///
    /// let p = TemplateElement::<()>::new("p");
    /// assert_eq!(p.tag, "p");
    /// ```
    #[must_use]
    pub fn new(tag: impl Into<Text>) -> Self {
        Self {
            tag: tag.into(),
            attributes: Vec::new(),
            listeners: Vec::new(),
            children: Vec::new(),
            view: None,
        }
    }
}

/// What a braced child of a template can be: text (strings, characters, numbers), another
/// template node, or a list or option of those.
pub trait TemplateChild<H, V = ()> {
    /// Adds this child's nodes to `out`.
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>);
}

impl<H, V> TemplateChild<H, V> for TemplateNode<H, V> {
    fn push_into(self, out: &mut Vec<Self>) {
        out.push(self);
    }
}

impl<H, V> TemplateChild<H, V> for Text {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        out.push(TemplateNode::Text(self));
    }
}

impl<H, V> TemplateChild<H, V> for String {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        out.push(TemplateNode::Text(Cow::Owned(self)));
    }
}

impl<H, V> TemplateChild<H, V> for &str {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        out.push(TemplateNode::Text(Cow::Owned(self.to_owned())));
    }
}

impl<H, V> TemplateChild<H, V> for &String {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        out.push(TemplateNode::Text(Cow::Owned(self.clone())));
    }
}

impl<H, V, T: TemplateChild<H, V>> TemplateChild<H, V> for Option<T> {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        if let Some(child) = self {
            child.push_into(out);
        }
    }
}

impl<H, V, T: TemplateChild<H, V>> TemplateChild<H, V> for Vec<T> {
    fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
        // One fragment, so a list that grows or shrinks moves no sibling after it.
        let mut children = Vec::with_capacity(self.len());
        for child in self {
            child.push_into(&mut children);
        }
        out.push(TemplateNode::Fragment(Fragment {
            tag: 0,
            key: None,
            children,
        }));
    }
}

macro_rules! display_child {
    ($($t:ty),*) => {$(
        impl<H, V> TemplateChild<H, V> for $t {
            fn push_into(self, out: &mut Vec<TemplateNode<H, V>>) {
                out.push(TemplateNode::Text(Cow::Owned(self.to_string())));
            }
        }
    )*};
}

display_child!(
    char, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64
);

/// What an attribute value can be. `None` leaves the attribute off, so `disabled={false}`
/// writes no `disabled` attribute and `disabled={true}` writes an empty one, as HTML boolean
/// attributes work.
pub trait AttributeValue {
    /// The value, or `None` for no attribute.
    fn into_attribute(self) -> Option<Text>;
}

impl AttributeValue for bool {
    fn into_attribute(self) -> Option<Text> {
        self.then_some(Cow::Borrowed(""))
    }
}

impl AttributeValue for Text {
    fn into_attribute(self) -> Option<Text> {
        Some(self)
    }
}

impl AttributeValue for String {
    fn into_attribute(self) -> Option<Text> {
        Some(Cow::Owned(self))
    }
}

impl AttributeValue for &str {
    fn into_attribute(self) -> Option<Text> {
        Some(Cow::Owned(self.to_owned()))
    }
}

impl AttributeValue for &String {
    fn into_attribute(self) -> Option<Text> {
        Some(Cow::Owned(self.clone()))
    }
}

impl<T: AttributeValue> AttributeValue for Option<T> {
    fn into_attribute(self) -> Option<Text> {
        self.and_then(AttributeValue::into_attribute)
    }
}

macro_rules! display_attribute {
    ($($t:ty),*) => {$(
        impl AttributeValue for $t {
            fn into_attribute(self) -> Option<Text> {
                Some(Cow::Owned(self.to_string()))
            }
        }
    )*};
}

display_attribute!(
    char, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64
);

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes<T: TemplateChild<()>>(child: T) -> Vec<TemplateNode<()>> {
        let mut out = Vec::new();
        child.push_into(&mut out);
        out
    }

    #[test]
    fn values_become_text_and_lists_become_one_fragment() {
        assert_eq!(nodes(42_u32), [TemplateNode::Text(Cow::Borrowed("42"))]);
        assert_eq!(nodes(None::<&str>), []);
        assert_eq!(
            nodes(vec!["a", "b"]),
            [TemplateNode::Fragment(Fragment {
                tag: 0,
                key: None,
                children: vec![
                    TemplateNode::Text(Cow::Borrowed("a")),
                    TemplateNode::Text(Cow::Borrowed("b")),
                ],
            })]
        );
    }

    #[test]
    fn false_and_none_leave_an_attribute_off() {
        assert_eq!(false.into_attribute(), None);
        assert_eq!(true.into_attribute().as_deref(), Some(""));
        assert_eq!(Some(3_i32).into_attribute().as_deref(), Some("3"));
        assert_eq!(None::<String>.into_attribute(), None);
    }

    #[test]
    fn every_on_name_has_an_event() {
        for name in [
            "click",
            "submit",
            "input",
            "change",
            "dragstart",
            "dragover",
            "drop",
        ] {
            assert!(Listen::from_name(name).is_some(), "{name}");
        }
    }
}
