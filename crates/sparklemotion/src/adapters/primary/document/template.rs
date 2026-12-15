//! Documents written with `html_document!`: mounting a template, patching it, and binding it
//! to an entity so it follows the entity's state.

use std::borrow::Cow;
use std::rc::Rc;

use gpui::{AnyView, App, AppContext as _, Context, Entity, Window};

use crate::adapters::secondary::engine::EngineError;
use crate::application::patch_template::{Listener, MountedTemplate, PatchStats, Patched};
use crate::domain::ids::NodeId;
use crate::domain::slot::SlotName;
use crate::domain::template::{Fragment, Listen, TemplateChild, TemplateNode, Text};

use super::events::{DomEvent, DomEventKind, Handler};
use super::{DocumentEvent, HtmlDocument};

/// Builds a document template from standard HTML and CSS (document mode).
///
/// The input is the content of a document's `<body>`: any HTML element, `class` and `style`
/// attributes, `<style>` blocks, and any number of top-level nodes. Text is written as string
/// literals. Braced values (`{name}`, `title={tooltip}`) are bound: evaluating the macro again
/// and passing the result to [`HtmlDocument::patch`] writes only what changed.
///
/// ```
/// use sparklemotion::html_document;
///
/// let name = "Ada";
/// let unread = 3;
/// let page = html_document! {
///     <style>"h1 { color: teal } .badge { font-weight: bold }"</style>
///     <h1 class="title">"Hello, " {name}</h1>
///     <p>"You have " <span class="badge">{unread}</span> " new messages."</p>
///     <input type="checkbox" checked={unread > 0} disabled>
/// };
/// assert_eq!(page.nodes().len(), 4);
/// ```
///
/// # Syntax
///
/// - Names may hold hyphens: `<my-widget>`, `data-id="7"`, `aria-label={label}`.
/// - Void elements (`br`, `hr`, `img`, `input`, `link`, `meta`, ..) end at `>`; `<br />` works too.
/// - A bare attribute (`disabled`) is present and empty. A bound `bool` writes it or leaves it
///   off, and so does an `Option`.
/// - `on:click={handler}` (also `on:submit`, `on:input`, `on:change`, `on:dragstart`,
///   `on:dragover`, `on:drop`) attaches a Rust handler, called with the
///   [`DomEvent`] as it bubbles.
/// - `{if ..}` and `{for ..}` work as in native `html!`. `key={..}` on the element a `for`
///   repeats matches items by key, so a reordered list moves its nodes; without it, lists patch
///   by position.
/// - A braced child can be text (strings, numbers, characters), another template, or a list
///   or option of those.
/// - `<@{view} />` puts a native GPUI view in the document: it becomes a `<gpui-view>` slot
///   that CSS lays out, and the view paints in that box. The view is named after its entity,
///   so it stays the same across patches.
///
/// # Checked at compile time
///
/// - `<style>` literals and `style="..."` literals are checked for CSS syntax errors. An
///   unknown property name is a warning, with the nearest known name as a hint.
/// - A tag that is not an HTML element and has no hyphen is a warning (a deprecation lint, the
///   only warning a macro can raise): `#![deny(deprecated)]` makes it an error.
/// - `<html>`, `<head>`, `<body>` and `<script>` are errors, as are unknown `on:` events.
pub use sparklemotion_macros::html_document;

/// Checks a CSS string literal for syntax errors at compile time and expands to it.
///
/// ```
/// use sparklemotion::css;
///
/// const THEME: &str = css!("
///     :root { --accent: teal }
///     a { color: var(--accent) }
/// ");
/// assert!(THEME.contains("--accent"));
/// ```
///
/// A literal with a syntax error does not compile:
///
/// ```compile_fail
/// let broken = sparklemotion::css!("a { color: teal");
/// ```
pub use sparklemotion_macros::css;

/// An event handler in a template.
pub type EventHandler = Rc<dyn Fn(&DomEvent, &mut Window, &mut App)>;

/// The page a template is written into: its content goes in `<body>`.
const SHELL: &str = "<!DOCTYPE html><html><head></head><body></body></html>";

/// What `html_document!` evaluates to: the content of a document's `<body>`, with its values
/// and handlers.
///
/// Make a view from it with [`HtmlDocument::from_template`], and patch the view with a later
/// evaluation through [`HtmlDocument::patch`]; [`HtmlDocument::bind`] does both from an
/// entity's state.
#[derive(Clone, Default)]
pub struct DocumentTemplate {
    nodes: Vec<TemplateNode<EventHandler, AnyView>>,
}

impl std::fmt::Debug for DocumentTemplate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentTemplate")
            .field("nodes", &self.nodes.len())
            .finish()
    }
}

impl DocumentTemplate {
    /// A template of `nodes`. The macro calls this; write templates with `html_document!`.
    #[must_use]
    pub const fn new(nodes: Vec<TemplateNode<EventHandler, AnyView>>) -> Self {
        Self { nodes }
    }

    /// The top-level nodes.
    #[must_use]
    pub fn nodes(&self) -> &[TemplateNode<EventHandler, AnyView>] {
        &self.nodes
    }
}

/// A template used as a child of another template, like a component.
impl TemplateChild<EventHandler, AnyView> for DocumentTemplate {
    fn push_into(self, out: &mut Vec<TemplateNode<EventHandler, AnyView>>) {
        out.push(TemplateNode::Fragment(Fragment {
            tag: 0,
            key: None,
            children: self.nodes,
        }));
    }
}

/// A view as `<@{view}>` puts it in a document template: the slot name it is mounted under,
/// taken from its entity so it stays the same while the view does, and the view. The macro
/// calls this.
pub fn slot_view(view: impl Into<AnyView>) -> (Text, AnyView) {
    let view = view.into();
    (Cow::Owned(format!("view-{}", view.entity_id())), view)
}

/// Wraps a closure as a template handler. `on:click={..}` calls this, so the closure's argument
/// types are known without annotations.
pub fn event_handler(f: impl Fn(&DomEvent, &mut Window, &mut App) + 'static) -> EventHandler {
    Rc::new(f)
}

/// Makes handlers that update the state a bound document shows. Passed to the render function
/// of [`HtmlDocument::bind`].
#[derive(Debug)]
pub struct Binder<T> {
    state: gpui::WeakEntity<T>,
}

impl<T> Clone for Binder<T> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
        }
    }
}

impl<T: 'static> Binder<T> {
    /// A handler that runs `f` on the state. Call `cx.notify()` in it to patch the document.
    pub fn listener(
        &self,
        f: impl Fn(&mut T, &DomEvent, &mut Window, &mut Context<'_, T>) + 'static,
    ) -> impl Fn(&DomEvent, &mut Window, &mut App) + 'static {
        let state = self.state.clone();
        move |event, window, cx| {
            if state
                .update(cx, |state, cx| f(state, event, window, cx))
                .is_err()
            {
                // The state is gone, and the document showing it with it.
            }
        }
    }
}

const fn dom_kind(event: Listen) -> DomEventKind {
    match event {
        Listen::Click => DomEventKind::Click,
        Listen::Submit => DomEventKind::Submit { values: Vec::new() },
        Listen::Input => DomEventKind::Input,
        Listen::Change => DomEventKind::Change,
        Listen::DragStart => DomEventKind::DragStart,
        Listen::DragOver => DomEventKind::DragOver,
        Listen::Drop => DomEventKind::Drop {
            paths: Vec::new(),
            dragged: None,
        },
    }
}

fn handlers(listeners: Vec<Listener<EventHandler>>) -> Vec<(DomEventKind, NodeId, Handler)> {
    listeners
        .into_iter()
        .map(|l| (dom_kind(l.event), l.node, l.handler))
        .collect()
}

impl HtmlDocument {
    /// A document whose `<body>` holds `template`, with the view's default options.
    ///
    /// ```no_run
    /// use gpui::AppContext as _;
    /// use sparklemotion::adapters::primary::document::HtmlDocument;
    /// use sparklemotion::html_document;
    ///
    /// # fn open(cx: &mut gpui::App) -> Result<(), sparklemotion::adapters::secondary::engine::EngineError> {
    /// let name = "Ada";
    /// let page = HtmlDocument::from_template(html_document! { <h1>"Hello, " {name}</h1> }, cx)?;
    /// let page = cx.new(|_| page);
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a template the engine refuses: a document limit, or an
    /// attribute value it does not accept.
    pub fn from_template(template: DocumentTemplate, cx: &mut App) -> Result<Self, EngineError> {
        let mut document = Self::new(SHELL, "", cx)?;
        let (mounted, patched) = document.handle().update(cx, |doc| mount(doc, template))?;
        document.attach(patched, cx);
        document.template = Some(mounted);
        Ok(document)
    }

    /// Patches the document from `template`, a new evaluation of the template it was made
    /// from: only the attributes and text that changed are written, and an `if` or `for` whose
    /// content changed is re-inserted. Returns the writes.
    ///
    /// A document not made from a template gets `template` in place of its body.
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a write the engine refuses. The body is then emptied,
    /// since what was written no longer matches the record of it, and the next patch writes the
    /// template afresh.
    pub fn patch(
        &mut self,
        template: DocumentTemplate,
        cx: &mut Context<'_, Self>,
    ) -> Result<PatchStats, EngineError> {
        let handle = self.handle();
        let Some(mut mounted) = self.template.take() else {
            self.model
                .update(cx, |model, cx| model.set_html(SHELL, cx))?;
            let (mounted, patched) = handle.update(cx, |doc| mount(doc, template))?;
            self.template = Some(mounted);
            return Ok(self.attach(patched, cx));
        };
        match handle.update(cx, |doc| mounted.patch(doc, template.nodes)) {
            Ok(patched) => {
                self.template = Some(mounted);
                Ok(self.attach(patched, cx))
            }
            Err(error) => {
                self.model.update(cx, |model, cx| {
                    model.set_node_handlers(Vec::new());
                    model.set_html(SHELL, cx)
                })?;
                Err(error)
            }
        }
    }

    /// Puts a template's handlers on its elements and its views in its slots, replacing the
    /// ones it had.
    fn attach(&self, patched: Patched<EventHandler, AnyView>, cx: &mut App) -> PatchStats {
        let Patched {
            stats,
            listeners,
            slots,
        } = patched;
        // The macro names each slot after its view's entity, so the names are always valid.
        let views = slots
            .into_iter()
            .filter_map(|(name, view)| SlotName::new(&name).ok().map(|name| (name, view)))
            .collect();
        self.model.update(cx, |model, _| {
            model.set_node_handlers(handlers(listeners));
            model.set_template_views(views);
        });
        stats
    }

    /// A document that shows `state` through `render`, and patches itself each time the entity
    /// notifies. Handlers made with the [`Binder`] update the state; calling `cx.notify()` in
    /// them patches the document.
    ///
    /// ```no_run
    /// use gpui::AppContext as _;
    /// use sparklemotion::adapters::primary::document::HtmlDocument;
    /// use sparklemotion::html_document;
    ///
    /// struct Counter {
    ///     count: u32,
    /// }
    ///
    /// # fn open(cx: &mut gpui::App) -> Result<(), sparklemotion::adapters::secondary::engine::EngineError> {
    /// let state = cx.new(|_| Counter { count: 0 });
    /// let page = HtmlDocument::bind(&state, |counter, binder| {
    ///     let add = binder.listener(|counter, _, _, cx| {
    ///         counter.count += 1;
    ///         cx.notify();
    ///     });
    ///     html_document! {
    ///         <button on:click={add}>"Clicked " {counter.count} " times"</button>
    ///     }
    /// }, cx)?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the [`EngineError`] of a first template the engine refuses. Later failures are
    /// reported as [`DocumentEvent::Failed`].
    pub fn bind<T: 'static>(
        state: &Entity<T>,
        render: impl Fn(&T, &Binder<T>) -> DocumentTemplate + 'static,
        cx: &mut App,
    ) -> Result<Entity<Self>, EngineError> {
        let binder = Binder {
            state: state.downgrade(),
        };
        let first = render(state.read(cx), &binder);
        let document = Self::from_template(first, cx)?;
        let page = cx.new(|_| document);
        let weak = page.downgrade();
        let subscription = cx.observe(state, move |state, cx| {
            let template = render(state.read(cx), &binder);
            let updated = weak.update(cx, |page, cx| {
                if let Err(error) = page.patch(template, cx) {
                    cx.emit(DocumentEvent::Failed(error.to_string()));
                }
            });
            if updated.is_err() {
                // The document is gone; dropping it dropped this subscription too.
            }
        });
        let held = state.clone().into_any();
        page.update(cx, |page, _| page.bindings.push((subscription, held)));
        Ok(page)
    }
}

/// Mounts `template` into the document's `<body>`.
fn mount(
    doc: &mut crate::adapters::secondary::engine::EngineDocument,
    template: DocumentTemplate,
) -> Result<(MountedTemplate, Patched<EventHandler, AnyView>), EngineError> {
    let body = doc
        .query_selector("body")?
        .ok_or(EngineError::NodeNotFound(NodeId(0)))?;
    MountedTemplate::mount(doc, body, template.nodes)
}
