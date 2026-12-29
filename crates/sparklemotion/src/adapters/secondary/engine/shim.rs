//! The CSS shim in front of the engine: every author stylesheet and `style` attribute passes
//! through [`cssshim`] before Stylo sees it, and the engine keeps what the shim needs to run
//! again when the media features change.
//!
//! The document remembers the original text of each `<style>` text node the shim read, keyed by
//! the node. When the caller's colour scheme, motion preference or hover capability changes,
//! the sheets whose output depends on them are shimmed again from the original and their text
//! replaced, which makes Blitz re-parse just those sheets. A resize does not re-run the shim.
//!
//! The same state carries the mirror attributes that stand in for the pseudo-classes the engine
//! never matches: `data-sparklemotion-focus-within` on every element that holds focus or contains the
//! focused element, and `data-sparklemotion-focus-visible` on an element in the `FocusVisible` state.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use blitz_dom::{LocalName, QualName, UserAgentStylesheet, local_name, ns};

use crate::adapters::secondary::css_shim::{
    self, Capabilities, Diagnostic, ExtractedRule, KeyframesRule, ShimCache, ShimEnvironment,
    ShimError, ShimFeature, ShimFeatures, ShimLimits, ShimMedia, Shimmed,
};
use crate::domain::ids::NodeId;
use crate::domain::viewport::MediaFeatures;

use super::document::{CheckedCss, EngineDocument};
use super::error::EngineError;
use super::form_state::FormState;
use super::limits::{LimitKind, Limits, widen};
use super::query::{blitz_id, domain_id};

/// Diagnostics a document keeps between calls to `take_css_diagnostics`.
const MAX_DIAGNOSTICS: usize = 256;

/// The `@property` registrations of every `--sparklemotion-*` name, parsed once per process.
static REGISTRATIONS: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(&css_shim::registration_css()));

/// Form controls Blitz leaves unstyled: a `<select>` gets the box of a field and shows its
/// selected option's label, which the document view keeps in `data-sparklemotion-label`. The rest is
/// Chrome's own user-agent sheet: the frame of a text control, the size of a check box, radio
/// button and slider, the margins around them, and the border box of a button.
///
/// The margins leave out the bottom one. Chrome lines a control up with the line's baseline by
/// the bottom edge of its box, and Blitz by the bottom edge of its margin box, so a bottom
/// margin would push the box up by its own height and the text beside the control down with
/// it. Without it the control's box sits on the baseline as it does in Chrome, and the space
/// the margin would have taken below the baseline is the line's descent, which the text of the
/// line fills anyway.
const FORMS: &str = "select{display:inline-block;box-sizing:border-box;min-width:4em;\
    min-height:1.6em;padding:2px 22px 2px 6px;border:1px solid #999;border-radius:4px;\
    background-color:white;white-space:nowrap;overflow:hidden;vertical-align:middle}\
    select::before{content:attr(data-sparklemotion-label)}\
    input[type=checkbox]{width:13px;height:13px;margin:3px 3px 0 4px;border:0;padding:0;\
    background:none;box-sizing:border-box}\
    input[type=radio]{width:13px;height:13px;margin:3px 3px 0 5px;border:0;padding:0;\
    background:none;box-sizing:border-box}\
    input[type=range]{width:129px;height:16px;margin:2px 2px 0 2px;border:0;padding:0;\
    background:none}\
    button,input[type=button],input[type=submit],input[type=reset]{box-sizing:border-box}\
    input,textarea,select,button{font:400 13.3333px Arial}\
    input:not([type=checkbox]):not([type=radio]):not([type=range]):not([type=button]):\
    not([type=submit]):not([type=reset]):not([type=file]):not([type=image]){\
    border:2px inset rgb(118,118,118);padding:1px 2px}\
    textarea{border:1px solid rgb(118,118,118);padding:2px}";

static FORM_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(FORMS));

/// The user-agent sheet a quirks-mode document is built with, which is Chrome's own: the
/// margins of an image with an `align` attribute, the properties a table does not inherit in
/// quirks mode, the border box of a text field, the margin under a form, and where the marker
/// of a list is drawn.
///
/// Chrome keeps this sheet apart from the one for standards-mode documents and appends it to
/// that one, so it applies to a quirks-mode document alone and wins over the rules of the
/// standards-mode sheet.
const QUIRKS: &str = "img[align=\"left\" i]{margin-right:3px}\
    img[align=\"right\" i]{margin-left:3px}\
    table{white-space:normal;line-height:normal;font-weight:normal;font-size:medium;\
    font-variant:normal;font-style:normal;text-align:start}\
    input:not([type=image i]),textarea{box-sizing:border-box}\
    form{margin-block-end:1em}\
    li{list-style-position:inside}\
    li dir,li menu,li ol,li ul{list-style-position:outside}\
    :is(dir,menu,ol,ul) dir,:is(dir,menu,ol,ul) menu,:is(dir,menu,ol,ul) ol,\
    :is(dir,menu,ol,ul) ul,:is(dir,menu,ol,ul) li{list-style-position:unset}";

static QUIRKS_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(QUIRKS));

/// The quirks-mode rule that gives a table the colour of the body (the quirks standard, §3.12).
///
/// The colour of the body is a value no stylesheet can say: it is the *used* colour of the body
/// element, which the engine works out and writes to the root element as a custom property,
/// which this rule reads. A table that declares a colour of its own keeps it, because an author
/// rule beats a user-agent one whatever the specificity.
const QUIRKS_COLOUR: &str = "table{color:var(--sparklemotion-quirks-body-colour,inherit)}";

static QUIRKS_COLOUR_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(QUIRKS_COLOUR));

/// `<gpui-view>` reserves a box for a native view: a block, sized by CSS or by the size the
/// view reports (`slots.rs`). Its children are not shown; the view paints there instead. An
/// element asked to fill a fullscreen window does, above everything (the view's `window.rs`).
/// Then the top layer (`top_layer.rs`): popovers, modal dialogs and their backdrops, as
/// Chrome's user-agent sheet styles them. The backdrop sits one z-index below its dialog:
/// at equal z-indices the backdrop, later in DOM order, wins Blitz's hit test and the
/// dialog ignores every pointer. Blitz's own sheet hides every popover with
/// `[popover]:not(:popover-open):not(dialog[open])`, whose `:popover-open` never matches, so the
/// open rule repeats its attribute selectors to outrank it; author rules still win, as an
/// author origin beats a user-agent one whatever the specificity.
const SLOTS: &str = "gpui-view{display:block}gpui-view>*{display:none}\
    [data-sparklemotion-fullscreen-element]{position:fixed!important;inset:0!important;\
    width:100%!important;height:100%!important;max-width:none!important;\
    max-height:none!important;margin:0!important;box-sizing:border-box!important;\
    z-index:2147483647!important}\
    [popover]:not([data-sparklemotion-popover-open]):not(dialog[open]){display:none}\
    [popover][popover][data-sparklemotion-popover-open][data-sparklemotion-popover-open]{display:block;\
    position:fixed;inset:0;width:fit-content;\
    height:fit-content;margin:auto;border:solid;padding:0.25em;overflow:auto;\
    color:CanvasText;background-color:Canvas;z-index:2147483647}\
    dialog[data-sparklemotion-modal]{position:fixed;inset:0;margin:auto;z-index:2147483647;\
    max-width:calc(100% - 6px - 2em);max-height:calc(100% - 6px - 2em);overflow:auto}\
    sparklemotion-backdrop{display:block;position:fixed;inset:0;background:rgba(0,0,0,0.1);\
    z-index:2147483646}";

static SLOT_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(SLOTS));

/// `font-optical-sizing: auto`, which Blitz leaves out: variable fonts with an optical size axis
/// (San Francisco) get the one Chrome and CoreText give them, the font size.
static OPTICAL_SIZING_SHEET: LazyLock<UserAgentStylesheet> =
    LazyLock::new(|| UserAgentStylesheet::parse(&css_shim::optical_sizing_css()));

/// The user-agent stylesheets a document with the shim is built with: Blitz's own, then the
/// registrations, so a moved property inherits as the real one does in every author sheet and
/// `style` attribute, then optical sizing, then the form controls Blitz does not style, then
/// `<gpui-view>` slots.
pub(super) fn user_agent_sheets(quirks: bool) -> Vec<UserAgentStylesheet> {
    let mut sheets = vec![
        UserAgentStylesheet::default_sheet(),
        REGISTRATIONS.clone(),
        OPTICAL_SIZING_SHEET.clone(),
        FORM_SHEET.clone(),
        SLOT_SHEET.clone(),
    ];
    if quirks {
        // Chrome appends the quirks-mode sheet to the standards-mode one, so it comes after
        // every rule of the standards-mode sheet and before the author's sheets.
        sheets.push(QUIRKS_SHEET.clone());
        // The rule that gives a table the colour of the body comes after Chrome's own quirks
        // sheet, so it wins over the rules of the standards-mode sheet, and before the
        // author's sheets, so an author rule still wins over it.
        sheets.push(QUIRKS_COLOUR_SHEET.clone());
    }
    sheets
}

/// What the shim reported for stylesheets a loader returned. The provider writes it while the
/// engine fetches; the document reads it.
#[derive(Debug, Default)]
pub(super) struct LoadedSheetLog {
    pub(super) extracted: Vec<ExtractedRule>,
    pub(super) keyframes: Vec<KeyframesRule>,
    pub(super) features: ShimFeatures,
    pub(super) diagnostics: Vec<Diagnostic>,
}

impl LoadedSheetLog {
    pub(super) fn record(&mut self, shimmed: &Shimmed) {
        self.extracted.extend(shimmed.extracted.iter().cloned());
        self.keyframes.extend(shimmed.keyframes.iter().cloned());
        self.features.extend(shimmed.features);
        let room = MAX_DIAGNOSTICS.saturating_sub(self.diagnostics.len());
        self.diagnostics
            .extend(shimmed.diagnostics.iter().copied().take(room));
    }
}

/// Shared between a document and its provider.
pub(super) type SharedLog = Arc<Mutex<LoadedSheetLog>>;

/// The shim limits for one sheet that is not part of a document's running totals.
pub(super) const fn sheet_limits(limits: &Limits) -> ShimLimits {
    ShimLimits {
        max_input_bytes: limits.max_stylesheet_bytes,
        max_rewrites: limits.max_css_rewrites,
        max_rules: limits.max_css_rules,
        max_nesting_depth: limits.max_css_nesting_depth,
    }
}

/// One `<style>` text node the shim read. The DOM holds its output, so only what the shim needs
/// later is kept: the original text only when the output depends on the media features.
#[derive(Debug)]
struct Sheet {
    /// The size of the original text, which counts against `max_css_input_bytes`.
    bytes: usize,
    rewrites: usize,
    /// The original text, for a sheet that must be shimmed again when the media change.
    original: Option<String>,
    /// The hash of the output now in the DOM.
    output: u64,
    extracted: Vec<ExtractedRule>,
    keyframes: Vec<KeyframesRule>,
}

impl Sheet {
    fn new(original: &str, out: &Shimmed) -> Self {
        Self {
            bytes: original.len(),
            rewrites: out.rewrites,
            original: out.media_dependent.then(|| original.to_owned()),
            output: hash_of(&out.css),
            extracted: out.extracted.clone(),
            keyframes: out.keyframes.clone(),
        }
    }
}

fn hash_of(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// Stylesheet text on its way to the engine: measured, shimmed, and measured again when the shim
/// changed it.
pub(super) struct ShimmedSheet<'a> {
    pub(super) checked: CheckedCss<'a>,
    /// The shim's result, or `None` when the document reads CSS raw.
    pub(super) shimmed: Option<Arc<Shimmed>>,
}

/// A document's shim state.
#[derive(Debug)]
pub(super) struct ShimState {
    env: ShimEnvironment,
    cache: ShimCache,
    sheets: BTreeMap<NodeId, Sheet>,
    diagnostics: Vec<Diagnostic>,
    loaded: SharedLog,
    /// Elements in the `Focus` state.
    focused: BTreeSet<NodeId>,
    /// Elements that carry `data-sparklemotion-focus-within` now.
    within: BTreeSet<NodeId>,
    /// Interaction with form controls, and whether their mirrors are up to date.
    pub(super) forms: FormState,
    /// What the CSS the document was given (and inline styles set since) asks of Sparklemotion. A
    /// feature stays set once seen: the work it enables is cheap to skip and harmless to run.
    pub(super) features: ShimFeatures,
    /// The opacity and transform transitions Sparklemotion runs, and the elements it runs them for.
    pub(super) bindings: super::bindings::BindingState,
    /// Elements kept displayed while their exit transitions run.
    pub(super) discrete: super::discrete::DiscreteState,
    /// The scroll-driven animations Sparklemotion runs, and the style overrides it wrote for them.
    pub(super) timelines: super::timelines::TimelineState,
    /// The `@starting-style` rules added back, and which elements they matched.
    pub(super) starting: super::starting_style::StartingState,
}

impl ShimState {
    pub(super) fn new(
        capabilities: Capabilities,
        media: MediaFeatures,
        quirks: bool,
        loaded: SharedLog,
    ) -> Self {
        Self {
            env: ShimEnvironment {
                media: ShimMedia::from(media),
                capabilities,
                quirks,
            },
            cache: ShimCache::default(),
            sheets: BTreeMap::new(),
            diagnostics: Vec::new(),
            loaded,
            focused: BTreeSet::new(),
            within: BTreeSet::new(),
            forms: FormState::default(),
            features: ShimFeatures::default(),
            bindings: super::bindings::BindingState::default(),
            discrete: super::discrete::DiscreteState::default(),
            timelines: super::timelines::TimelineState::default(),
            starting: super::starting_style::StartingState::default(),
        }
    }

    pub(super) const fn env(&self) -> ShimEnvironment {
        self.env
    }

    /// The limits for one more sheet: what is left of the document's CSS byte and rewrite
    /// budgets, not counting `except`, which the new text replaces.
    fn limits(&self, limits: &Limits, except: Option<NodeId>) -> (ShimLimits, usize) {
        let others = || self.sheets.iter().filter(|(id, _)| Some(**id) != except);
        let held_bytes: usize = others().map(|(_, s)| s.bytes).sum();
        let held_rewrites: usize = others().map(|(_, s)| s.rewrites).sum();
        let shim = ShimLimits {
            max_input_bytes: limits.max_css_input_bytes.saturating_sub(held_bytes),
            max_rewrites: limits.max_css_rewrites.saturating_sub(held_rewrites),
            max_rules: limits.max_css_rules,
            max_nesting_depth: limits.max_css_nesting_depth,
        };
        (shim, held_bytes)
    }

    fn note(&mut self, shimmed: &Shimmed) {
        self.features.extend(shimmed.features);
        let room = MAX_DIAGNOSTICS.saturating_sub(self.diagnostics.len());
        self.diagnostics
            .extend(shimmed.diagnostics.iter().copied().take(room));
    }

    fn forget(&mut self, ids: &BTreeSet<NodeId>) {
        self.sheets.retain(|id, _| !ids.contains(id));
        self.focused.retain(|id| !ids.contains(id));
        self.within.retain(|id| !ids.contains(id));
        self.forms.forget(ids);
        self.timelines.forget(ids);
        self.starting.forget(ids);
        self.discrete.forget(ids);
        self.bindings.forget(ids);
    }
}

/// The error for CSS over the document's input budget.
fn too_large(error: ShimError, held: usize) -> EngineError {
    match error {
        ShimError::InputTooLarge { observed, max } => EngineError::LimitExceeded {
            limit: LimitKind::CssInputBytes,
            observed: widen(held.saturating_add(observed)),
            max: widen(held.saturating_add(max)),
        },
    }
}

/// Marks the parent of `node` for a restyle.
///
/// The mirror attributes stand in for pseudo-classes, and an author rule can match an
/// ancestor of the element through `:has()`: `.field:has(input:not(:placeholder-shown))`.
/// When the attribute on the element changes, the ancestor's rule has to be matched again,
/// or the rule keeps the answer it had, and the elements the ancestor's rule styles with it.
/// Blitz tells the parent when an attribute is *set*, but not when one is *cleared* (see its
/// mutator), so the parent is marked here.
fn restyle_parent(doc: &mut blitz_dom::BaseDocument, node: blitz_traits::node_id::NodeId) {
    let Some(parent) = doc.get_node(node).and_then(|n| n.parent) else {
        return;
    };
    if let Some(parent) = doc.get_node_mut(parent) {
        parent.set_restyle_hint(blitz_dom::RestyleHint::restyle_subtree());
    }
}

impl EngineDocument {
    /// Shims stylesheet text that will replace the text node `replacing`, or be new. `None`
    /// when the document reads CSS raw.
    pub(super) fn shim_sheet(
        &mut self,
        css: &str,
        replacing: Option<NodeId>,
    ) -> Result<Option<Arc<Shimmed>>, EngineError> {
        let limits = self.limits;
        let Some(state) = self.shim.as_mut() else {
            return Ok(None);
        };
        let (shim_limits, held) = state.limits(&limits, replacing);
        let env = state.env;
        let out = state
            .cache
            .stylesheet(css, env, &shim_limits)
            .map_err(|e| too_large(e, held))?;
        state.note(&out);
        Ok(Some(out))
    }

    /// Measures `original` against the CSS limits, shims it, and measures the output again when
    /// the shim changed it. The original is measured first, so a sheet over a limit is refused
    /// before the shim copies it.
    pub(super) fn shim_checked<'a>(
        &mut self,
        original: &'a str,
        replacing: Option<NodeId>,
    ) -> Result<ShimmedSheet<'a>, EngineError> {
        let checked = self.checked_css(original)?;
        let shimmed = self.shim_sheet(original, replacing)?;
        let checked = match &shimmed {
            Some(out) if out.rewrites > 0 => {
                let again = self.checked_css(&out.css)?;
                CheckedCss {
                    text: Cow::Owned(again.text.into_owned()),
                    work: again.work,
                }
            }
            _ => checked,
        };
        Ok(ShimmedSheet { checked, shimmed })
    }

    /// Remembers what the shim made of the `<style>` text node `node`.
    pub(super) fn record_sheet(&mut self, node: NodeId, original: &str, output: &Shimmed) {
        if let Some(state) = self.shim.as_mut() {
            state.sheets.insert(node, Sheet::new(original, output));
        }
    }

    /// Shims the declarations of a `style` attribute.
    pub(super) fn shim_inline(&mut self, css: &str) -> Result<Option<String>, EngineError> {
        let limits = self.limits;
        let Some(state) = self.shim.as_mut() else {
            return Ok(None);
        };
        let shim_limits = ShimLimits {
            max_input_bytes: limits.max_inline_style_bytes,
            ..state.limits(&limits, None).0
        };
        let env = state.env;
        let out = state
            .cache
            .declarations(css, env, &shim_limits)
            .map_err(|e| too_large(e, 0))?;
        state.note(&out);
        if out.rewrites == 0 {
            return Ok(None);
        }
        // A rewrite makes the text longer, so the result is measured again.
        limits.check(LimitKind::InlineStyleBytes, widen(out.css.len()))?;
        Ok(Some(out.css.clone()))
    }

    /// Forgets what is kept per node for `ids`, which are about to leave the tree: the shim's
    /// sheets, focus and form state, and password values.
    pub(super) fn forget_nodes(&mut self, ids: &BTreeSet<NodeId>) {
        self.secrets.forget(ids);
        self.line_heights
            .borrow_mut()
            .retain(|id, _| !ids.contains(id));
        self.baseline_aligns
            .borrow_mut()
            .retain(|id, _| !ids.contains(id));
        if let Some(state) = self.shim.as_mut() {
            state.forget(ids);
        }
    }

    /// True when anything is kept per node, so a removal must find the ids it forgets.
    pub(super) fn tracks_nodes(&self) -> bool {
        !self.secrets.is_empty()
            || self.shim.as_ref().is_some_and(|s| {
                !s.sheets.is_empty()
                    || !s.focused.is_empty()
                    || !s.within.is_empty()
                    || !s.forms.is_empty()
                    || !s.timelines.is_empty()
                    || !s.starting.is_empty()
                    || !s.discrete.is_empty()
                    || !s.bindings.is_empty()
            })
    }

    /// Runs the shim over the `<style>` text and `style` attributes the parser produced. The
    /// source scan has already measured and clamped them.
    pub(super) fn shim_parsed_tree(&mut self) -> Result<(), EngineError> {
        if self.shim.is_none() {
            return Ok(());
        }
        let mut sheets = Vec::new();
        let mut inline = Vec::new();
        let mut stack = vec![self.doc.root_node().id];
        while let Some(id) = stack.pop() {
            let Some(node) = self.doc.get_node(id) else {
                continue;
            };
            if let Some(element) = node.element_data() {
                if element.name.local == local_name!("style") {
                    for child in &node.children {
                        if let Some(text) = self.doc.get_node(*child).and_then(|n| n.text_data()) {
                            sheets.push((domain_id(*child), text.content.clone()));
                        }
                    }
                }
                if let Some(style) = node.attr(local_name!("style")) {
                    inline.push((domain_id(id), style.to_owned()));
                }
            }
            stack.extend(node.children.iter().rev());
        }
        for (node, text) in sheets {
            let Some(out) = self.shim_sheet(&text, None)? else {
                continue;
            };
            if out.rewrites > 0 {
                // A rewrite makes the text longer, so the result is measured again.
                let css = self.checked_css(&out.css)?.text.into_owned();
                self.guard_mut("shim", |doc| {
                    doc.mutate().set_node_text(blitz_id(node), &css);
                })?;
            }
            self.record_sheet(node, &text, &out);
        }
        for (node, style) in inline {
            if let Some(css) = self.shim_inline(&style)? {
                self.guard_mut("shim", |doc| {
                    doc.mutate().set_attribute(
                        blitz_id(node),
                        QualName::new(None, ns!(), local_name!("style")),
                        &css,
                    );
                })?;
            }
        }
        Ok(())
    }

    /// Shims again, from their original text, the sheets whose output depends on the media
    /// features, when the features the shim reads have changed.
    pub(super) fn reshim_for_media(&mut self, media: MediaFeatures) -> Result<(), EngineError> {
        let limits = self.limits;
        let Some(state) = self.shim.as_mut() else {
            return Ok(());
        };
        let wanted = ShimMedia::from(media);
        if state.env.media == wanted {
            return Ok(());
        }
        state.env.media = wanted;
        let env = state.env;
        let targets: Vec<(NodeId, String)> = state
            .sheets
            .iter()
            .filter_map(|(id, s)| Some((*id, s.original.clone()?)))
            .collect();
        let mut changed = Vec::new();
        for (node, original) in targets {
            let (shim_limits, held) = state.limits(&limits, Some(node));
            let out = state
                .cache
                .stylesheet(&original, env, &shim_limits)
                .map_err(|e| too_large(e, held))?;
            let output = hash_of(&out.css);
            if let Some(sheet) = state.sheets.get_mut(&node)
                && sheet.output != output
            {
                *sheet = Sheet::new(&original, &out);
                changed.push((node, out));
            }
        }
        for (node, out) in changed {
            let checked = self.checked_css(&out.css)?.text.into_owned();
            self.guard_mut("reshim", |doc| {
                doc.mutate().set_node_text(blitz_id(node), &checked);
            })?;
        }
        Ok(())
    }

    /// Mirrors a `Focus` change into `data-sparklemotion-focus-within` on the element and its
    /// ancestors, and clears it from those that no longer contain a focused element.
    pub(super) fn mirror_focus(&mut self, node: NodeId, on: bool) -> Result<(), EngineError> {
        let Some(state) = self.shim.as_mut() else {
            return Ok(());
        };
        if on {
            state.focused.insert(node);
        } else {
            state.focused.remove(&node);
        }
        let focused: Vec<NodeId> = state.focused.iter().copied().collect();
        let mut wanted = BTreeSet::new();
        for start in focused {
            let mut current = self.doc.get_node(blitz_id(start)).map(|n| n.id);
            while let Some(id) = current {
                let Some(n) = self.doc.get_node(id) else {
                    break;
                };
                if n.is_element() {
                    wanted.insert(domain_id(id));
                }
                current = n.parent;
            }
        }
        let Some(state) = self.shim.as_mut() else {
            return Ok(());
        };
        let clear: Vec<NodeId> = state.within.difference(&wanted).copied().collect();
        let add: Vec<NodeId> = wanted.difference(&state.within).copied().collect();
        state.within = wanted;
        let name = attribute(":focus-within");
        self.guard_mut("mirror_focus", |doc| {
            let mut edit = doc.mutate();
            for id in clear {
                edit.clear_attribute(blitz_id(id), name.clone());
            }
            for id in add {
                edit.set_attribute(blitz_id(id), name.clone(), "");
            }
        })
    }

    /// Sets or clears the mirror attribute of `pseudo_class` on one element.
    pub(super) fn mirror_state(
        &mut self,
        node: NodeId,
        pseudo_class: &str,
        on: bool,
    ) -> Result<(), EngineError> {
        if self.shim.is_none() {
            return Ok(());
        }
        let name = attribute(pseudo_class);
        self.guard_mut("mirror_state", |doc| {
            let mut edit = doc.mutate();
            if on {
                edit.set_attribute(blitz_id(node), name, "");
            } else {
                edit.clear_attribute(blitz_id(node), name);
            }
            drop(edit);
            restyle_parent(doc, blitz_id(node));
        })
    }

    /// The rules the shim took out of the document's stylesheets (`@starting-style`,
    /// `@container`), for the tasks that implement them. Sheets set through the API and
    /// `<style>` elements come first, in the order their text was created, then sheets a loader
    /// returned. Empty when the document reads CSS raw.
    #[must_use]
    pub fn css_extracted_rules(&self) -> Vec<ExtractedRule> {
        let Some(state) = self.shim.as_ref() else {
            return Vec::new();
        };
        let mut rules: Vec<ExtractedRule> = state
            .sheets
            .values()
            .flat_map(|s| s.extracted.iter().cloned())
            .collect();
        rules.extend(
            state
                .loaded
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .extracted
                .iter()
                .cloned(),
        );
        rules
    }

    /// True when the document's CSS asks for a scroll-driven animation (`animation-timeline:
    /// scroll()`, a named scroll or view timeline). Its values follow scroll offsets, so a
    /// caller that scrolls without resolving (moving the last frame) must resolve after all.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let mut doc = EngineDocument::from_html("<p>x</p>", EngineOptions::default()).expect("parses");
    /// assert!(!doc.has_scroll_driven_animations());
    /// doc.add_stylesheet("p { animation: grow linear; animation-timeline: scroll() }")
    ///     .expect("adds");
    /// assert!(doc.has_scroll_driven_animations());
    /// # }
    /// ```
    #[must_use]
    pub fn has_scroll_driven_animations(&self) -> bool {
        self.wants_scroll_driven()
    }

    /// True when some CSS the document was given transitions `opacity` or a transform property,
    /// so the engine looks for those transitions when it resolves.
    pub(super) fn wants_bindings(&self) -> bool {
        self.wants(ShimFeature::Bindable)
    }

    /// True when some CSS the document was given has a transition with `allow-discrete`, so the
    /// engine looks for elements leaving with an exit transition when it resolves.
    pub(super) fn wants_discrete(&self) -> bool {
        self.wants(ShimFeature::AllowDiscrete)
    }

    /// True when some CSS the document was given, or an inline style set since, uses
    /// `font-optical-sizing`, so the engine mirrors its computed value when it resolves.
    pub(super) fn wants_optical_sizing(&self) -> bool {
        self.wants(ShimFeature::OpticalSizing)
    }

    /// True when some CSS the document was given clips a background to text, so the display
    /// list builder looks for the elements that do.
    pub(super) fn wants_background_clip_text(&self) -> bool {
        self.wants(ShimFeature::BackgroundClipText)
    }

    /// True when some CSS the document was given asks for a scroll-driven animation, so the
    /// engine looks for animated elements when it resolves.
    pub(super) fn wants_scroll_driven(&self) -> bool {
        self.wants(ShimFeature::ScrollDriven)
    }

    /// True when some CSS the document was given sets `scroll-snap-type`, `scroll-snap-align`
    /// or `scroll-snap-stop`, so the engine looks for the snap areas of the document when it
    /// builds.
    pub(super) fn wants_scroll_snap(&self) -> bool {
        self.wants(ShimFeature::ScrollSnap)
    }

    /// True when the document's own CSS or a sheet a loader returned asks for `feature`.
    fn wants(&self, feature: ShimFeature) -> bool {
        self.shim.as_ref().is_some_and(|state| {
            state.features.contains(feature)
                || state
                    .loaded
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .features
                    .contains(feature)
        })
    }

    /// The `@keyframes` rule named `name` that applies: the last one defined, as in the
    /// cascade. Sheets a loader returned count as defined after the others. `None` when there
    /// is none, or the document reads CSS raw.
    ///
    /// ```
    /// # #[cfg(feature = "document")]
    /// # {
    /// use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineOptions};
    ///
    /// let mut doc = EngineDocument::from_html("<p>x</p>", EngineOptions::default()).expect("parses");
    /// doc.add_stylesheet("@keyframes fade { from { opacity: 0 } 50%, to { opacity: 1 } }")
    ///     .expect("adds");
    /// let fade = doc.css_keyframes("fade").expect("found");
    /// assert_eq!(fade.frames.len(), 2);
    /// assert_eq!(fade.frames[1].selectors, ["50%, to"]);
    /// # }
    /// ```
    #[must_use]
    pub fn css_keyframes(&self, name: &str) -> Option<KeyframesRule> {
        let state = self.shim.as_ref()?;
        let loaded = state.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let found = loaded.keyframes.iter().rev().find(|k| k.name == name);
        if let Some(rule) = found {
            return Some(rule.clone());
        }
        drop(loaded);
        state
            .sheets
            .values()
            .rev()
            .flat_map(|s| s.keyframes.iter().rev())
            .find(|k| k.name == name)
            .cloned()
    }

    /// Takes what the shim could not rewrite since the last call: unparseable rules, and the
    /// rewrite, rule and nesting limits, each at its place in the original text. At most 256
    /// are kept.
    pub fn take_css_diagnostics(&mut self) -> Vec<Diagnostic> {
        let Some(state) = self.shim.as_mut() else {
            return Vec::new();
        };
        let mut out = std::mem::take(&mut state.diagnostics);
        let mut loaded = state.loaded.lock().unwrap_or_else(PoisonError::into_inner);
        let room = MAX_DIAGNOSTICS.saturating_sub(out.len());
        out.extend(loaded.diagnostics.drain(..).take(room));
        out
    }

    /// The capability table the shim answers `@supports` from, or `None` when the document
    /// reads CSS raw.
    #[must_use]
    pub fn css_capabilities(&self) -> Option<Capabilities> {
        self.shim.as_ref().map(|s| s.env.capabilities)
    }

    /// The `@supports` condition as the shim rewrites it, or as given when the document reads
    /// CSS raw.
    pub(super) fn shim_condition(&self, condition: &str) -> String {
        self.shim.as_ref().map_or_else(
            || condition.to_owned(),
            |s| css_shim::shim_supports_condition(condition, s.env.capabilities),
        )
    }
}

/// The mirror attribute of a pseudo-class the shim rewrites.
fn attribute(pseudo_class: &str) -> QualName {
    let name = css_shim::mirror_attribute(pseudo_class).unwrap_or("data-sparklemotion-state");
    QualName::new(None, ns!(), LocalName::from(name))
}
