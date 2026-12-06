use std::borrow::Cow;
use std::collections::BTreeMap;

use super::*;
use crate::domain::template::{Fragment, TemplateElement};

/// A document held as plain data: each node's tag (or text), attributes and children.
#[derive(Default)]
struct FakeDom {
    nodes: BTreeMap<u64, FakeNode>,
    next: u64,
    writes: Vec<String>,
}

#[derive(Default)]
struct FakeNode {
    tag: Option<String>,
    text: String,
    attributes: Vec<(String, String)>,
    children: Vec<u64>,
    parent: Option<u64>,
}

impl FakeDom {
    fn new() -> Self {
        let mut dom = Self::default();
        dom.nodes.insert(
            0,
            FakeNode {
                tag: Some("body".into()),
                ..FakeNode::default()
            },
        );
        dom.next = 1;
        dom
    }

    fn create(&mut self, parent: NodeId, before: Option<NodeId>, node: FakeNode) -> NodeId {
        let id = self.next;
        self.next += 1;
        self.nodes.insert(
            id,
            FakeNode {
                parent: Some(parent.0),
                ..node
            },
        );
        let siblings = &mut self.nodes.get_mut(&parent.0).expect("parent").children;
        let at = before
            .and_then(|b| siblings.iter().position(|c| *c == b.0))
            .unwrap_or(siblings.len());
        siblings.insert(at, id);
        NodeId(id)
    }

    fn html(&self, id: u64) -> String {
        let node = &self.nodes[&id];
        let Some(tag) = &node.tag else {
            return format!("'{}'", node.text);
        };
        let attrs = node
            .attributes
            .iter()
            .fold(String::new(), |out, (n, v)| out + " " + n + "=" + v);
        let children: String = node.children.iter().map(|c| self.html(*c)).collect();
        format!("<{tag}{attrs}>{children}</{tag}>")
    }

    fn body(&self) -> String {
        self.html(0)
    }
}

impl TemplateDom for FakeDom {
    type Error = String;

    fn apply(&mut self, op: DomOp<'_>) -> Result<Option<NodeId>, String> {
        self.writes.push(format!("{op:?}"));
        Ok(match op {
            DomOp::InsertElement {
                parent,
                before,
                tag,
                attributes,
            } => Some(
                self.create(
                    parent,
                    before,
                    FakeNode {
                        tag: Some(tag.into()),
                        attributes: attributes
                            .iter()
                            .map(|(n, v)| ((*n).into(), (*v).into()))
                            .collect(),
                        ..FakeNode::default()
                    },
                ),
            ),
            DomOp::InsertText {
                parent,
                before,
                text,
            } => Some(self.create(
                parent,
                before,
                FakeNode {
                    text: text.into(),
                    ..FakeNode::default()
                },
            )),
            DomOp::SetText { node, text } => {
                self.nodes.get_mut(&node.0).ok_or("gone")?.text = text.into();
                None
            }
            DomOp::SetAttribute { node, name, value } => {
                let attributes = &mut self.nodes.get_mut(&node.0).ok_or("gone")?.attributes;
                match attributes.iter_mut().find(|(n, _)| n == name) {
                    Some(slot) => slot.1 = value.into(),
                    None => attributes.push((name.into(), value.into())),
                }
                None
            }
            DomOp::RemoveAttribute { node, name } => {
                let attributes = &mut self.nodes.get_mut(&node.0).ok_or("gone")?.attributes;
                attributes.retain(|(n, _)| n != name);
                None
            }
            DomOp::Move { node, before } => {
                let parent = self
                    .nodes
                    .get(&node.0)
                    .ok_or("gone")?
                    .parent
                    .ok_or("root")?;
                let siblings = &mut self.nodes.get_mut(&parent).ok_or("gone")?.children;
                siblings.retain(|c| *c != node.0);
                let at = before
                    .and_then(|b| siblings.iter().position(|c| *c == b.0))
                    .unwrap_or(siblings.len());
                siblings.insert(at, node.0);
                None
            }
            DomOp::Remove { node } => {
                let parent = self.nodes.remove(&node.0).ok_or("gone")?.parent;
                if let Some(parent) = parent.and_then(|p| self.nodes.get_mut(&p)) {
                    parent.children.retain(|c| *c != node.0);
                }
                None
            }
        })
    }
}

type Node = TemplateNode<&'static str>;

fn text(value: impl Into<Cow<'static, str>>) -> Node {
    TemplateNode::Text(value.into())
}

fn element(tag: &'static str, attributes: &[(&'static str, &str)], children: Vec<Node>) -> Node {
    let mut element = TemplateElement::new(tag);
    element.attributes = attributes
        .iter()
        .map(|(n, v)| (Cow::Borrowed(*n), Cow::Owned((*v).to_owned())))
        .collect();
    element.children = children;
    TemplateNode::Element(element)
}

fn fragment(tag: u32, children: Vec<Node>) -> Node {
    TemplateNode::Fragment(Fragment {
        tag,
        key: None,
        children,
    })
}

/// `<p class={class}>"Count: " {count}</p>`, with an `if` and a `for` after it.
fn page(count: u32, class: &str, signed_in: bool, items: &[&str]) -> Vec<Node> {
    vec![
        element(
            "p",
            &[("class", class)],
            vec![text("Count: "), text(count.to_string())],
        ),
        fragment(
            u32::from(!signed_in),
            vec![if signed_in {
                element("b", &[], vec![text("Welcome")])
            } else {
                element("a", &[("href", "#in")], vec![text("Sign in")])
            }],
        ),
        fragment(
            0,
            items
                .iter()
                .map(|item| fragment(0, vec![element("li", &[], vec![text((*item).to_owned())])]))
                .collect(),
        ),
        element("footer", &[], vec![]),
    ]
}

fn mounted(nodes: Vec<Node>) -> (FakeDom, MountedTemplate) {
    let mut dom = FakeDom::new();
    let (template, patched) = MountedTemplate::mount(&mut dom, NodeId(0), nodes).expect("mount");
    assert_eq!(patched.stats.removed, 0);
    dom.writes.clear();
    (dom, template)
}

#[test]
fn a_mount_joins_adjacent_text_into_one_node() {
    let (dom, template) = mounted(page(1, "big", true, &["a", "b"]));
    assert_eq!(
        dom.body(),
        "<body><p class=big>'Count: 1'</p><b>'Welcome'</b><li>'a'</li><li>'b'</li><footer></footer></body>"
    );
    assert_eq!(template.top_level_nodes(), 5);
}

#[test]
fn changing_a_bound_text_writes_only_that_text() {
    let (mut dom, mut template) = mounted(page(1, "big", true, &["a"]));
    let patched = template
        .patch(&mut dom, page(2, "big", true, &["a"]))
        .expect("patch");
    assert_eq!(
        patched.stats,
        PatchStats {
            texts: 1,
            ..PatchStats::default()
        }
    );
    assert_eq!(dom.writes.len(), 1, "{:?}", dom.writes);
    assert!(dom.body().contains("'Count: 2'"));
}

#[test]
fn the_same_values_write_nothing() {
    let (mut dom, mut template) = mounted(page(1, "big", true, &["a"]));
    let patched = template
        .patch(&mut dom, page(1, "big", true, &["a"]))
        .expect("patch");
    assert!(patched.stats.is_empty());
    assert_eq!(dom.writes, Vec::<String>::new());
}

#[test]
fn attributes_are_set_and_removed() {
    let (mut dom, mut template) = mounted(page(1, "big", true, &[]));
    template
        .patch(&mut dom, page(1, "small", true, &[]))
        .expect("patch");
    assert!(dom.body().contains("<p class=small>"));
    let bare = vec![element("p", &[], vec![text("Count: 1")])];
    let patched = template.patch(&mut dom, bare).expect("patch");
    assert_eq!(patched.stats.attributes, 1);
    assert!(
        dom.body().starts_with("<body><p>'Count: 1'</p></body>"),
        "{}",
        dom.body()
    );
}

#[test]
fn a_new_branch_replaces_the_old_one_in_place() {
    let (mut dom, mut template) = mounted(page(1, "big", true, &["a"]));
    let patched = template
        .patch(&mut dom, page(1, "big", false, &["a"]))
        .expect("patch");
    assert_eq!(patched.stats.removed, 1);
    assert_eq!(patched.stats.inserted, 2, "the link and its text");
    assert_eq!(
        dom.body(),
        "<body><p class=big>'Count: 1'</p><a href=#in>'Sign in'</a><li>'a'</li><footer></footer></body>"
    );
}

#[test]
fn a_list_grows_before_the_node_after_it_and_shrinks_from_the_end() {
    let (mut dom, mut template) = mounted(page(1, "big", true, &["a"]));
    template
        .patch(&mut dom, page(1, "big", true, &["a", "b", "c"]))
        .expect("grow");
    assert!(
        dom.body()
            .ends_with("<li>'a'</li><li>'b'</li><li>'c'</li><footer></footer></body>"),
        "{}",
        dom.body()
    );
    template
        .patch(&mut dom, page(1, "big", true, &["z"]))
        .expect("shrink");
    assert!(
        dom.body()
            .ends_with("<b>'Welcome'</b><li>'z'</li><footer></footer></body>"),
        "{}",
        dom.body()
    );
    template
        .patch(&mut dom, page(1, "big", true, &[]))
        .expect("empty");
    template
        .patch(&mut dom, page(1, "big", true, &["again"]))
        .expect("refill");
    assert!(
        dom.body()
            .ends_with("<b>'Welcome'</b><li>'again'</li><footer></footer></body>"),
        "an emptied list still knows where its items go: {}",
        dom.body()
    );
}

#[test]
fn empty_text_gets_a_node_when_it_fills_in() {
    let view = |name: &'static str| {
        vec![element(
            "p",
            &[],
            vec![text(name), element("i", &[], vec![])],
        )]
    };
    let (mut dom, mut template) = mounted(view(""));
    assert_eq!(dom.body(), "<body><p><i></i></p></body>");
    template.patch(&mut dom, view("Ada")).expect("fill");
    assert_eq!(dom.body(), "<body><p>'Ada'<i></i></p></body>");
}

#[test]
fn handlers_are_reported_on_their_nodes_after_every_patch() {
    let view = |n: u32| {
        vec![TemplateNode::Element(TemplateElement {
            tag: Cow::Borrowed("button"),
            attributes: Vec::new(),
            listeners: vec![(Listen::Click, "press")],
            children: vec![text(n.to_string())],
            view: None,
        })]
    };
    let mut dom = FakeDom::new();
    let (mut template, patched) =
        MountedTemplate::mount(&mut dom, NodeId(0), view(1)).expect("mount");
    assert_eq!(patched.listeners.len(), 1);
    let node = patched.listeners[0].node;
    let patched = template.patch(&mut dom, view(2)).expect("patch");
    assert_eq!(
        patched.listeners,
        [Listener {
            node,
            event: Listen::Click,
            handler: "press",
        }]
    );
}

fn keyed_list(items: &[&str]) -> Vec<Node> {
    vec![
        element("h2", &[], vec![text("List")]),
        fragment(
            0,
            items
                .iter()
                .map(|item| {
                    TemplateNode::Fragment(Fragment {
                        tag: 0,
                        key: Some(Cow::Owned((*item).to_owned())),
                        children: vec![element("li", &[], vec![text((*item).to_owned())])],
                    })
                })
                .collect(),
        ),
        element("footer", &[], vec![]),
    ]
}

/// The `li` node of each item, by its text.
fn items(dom: &FakeDom) -> Vec<(String, u64)> {
    dom.nodes[&0]
        .children
        .iter()
        .filter(|c| dom.nodes[c].tag.as_deref() == Some("li"))
        .map(|c| (dom.nodes[&dom.nodes[c].children[0]].text.clone(), *c))
        .collect()
}

#[test]
fn a_keyed_list_moves_its_nodes_when_reordered() {
    let (mut dom, mut template) = mounted(keyed_list(&["a", "b", "c", "d"]));
    let before: BTreeMap<String, u64> = items(&dom).into_iter().collect();
    let patched = template
        .patch(&mut dom, keyed_list(&["d", "a", "b", "c"]))
        .expect("patch");
    assert_eq!(
        patched.stats,
        PatchStats {
            moved: 1,
            ..PatchStats::default()
        }
    );
    let after = items(&dom);
    assert_eq!(
        after.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
        ["d", "a", "b", "c"]
    );
    for (text, id) in &after {
        assert_eq!(before[text], *id, "{text} kept its node");
    }
    assert!(dom.body().ends_with("<footer></footer></body>"));
}

#[test]
fn removing_the_first_keyed_item_removes_only_it() {
    let (mut dom, mut template) = mounted(keyed_list(&["a", "b", "c"]));
    let before: BTreeMap<String, u64> = items(&dom).into_iter().collect();
    let patched = template
        .patch(&mut dom, keyed_list(&["b", "c"]))
        .expect("patch");
    assert_eq!(
        patched.stats,
        PatchStats {
            removed: 1,
            ..PatchStats::default()
        }
    );
    assert_eq!(
        items(&dom),
        [("b".to_owned(), before["b"]), ("c".to_owned(), before["c"])]
    );
}

#[test]
fn a_keyed_list_reversed_inserts_and_removes_in_place() {
    let (mut dom, mut template) = mounted(keyed_list(&["a", "b", "c", "d", "e"]));
    template
        .patch(&mut dom, keyed_list(&["e", "x", "c", "b", "a"]))
        .expect("patch");
    assert_eq!(
        items(&dom)
            .iter()
            .map(|(t, _)| t.as_str())
            .collect::<Vec<_>>(),
        ["e", "x", "c", "b", "a"]
    );
    assert!(dom.body().starts_with("<body><h2>'List'</h2><li>'e'</li>"));
    assert!(dom.body().ends_with("<li>'a'</li><footer></footer></body>"));
}
