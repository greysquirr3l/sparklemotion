//! The properties the shim moves to `--sparklemotion-<property>`, and which capability a declaration in
//! an `@supports` condition asks about.

use std::fmt::Write as _;

use cssparser::{Parser, Token};

use super::capabilities::Capability;

/// A property Stylo's servo build drops at parse time. The shim renames each declaration of it
/// to `--sparklemotion-<name>`, so the value cascades and the owning task can read it back.
#[derive(Debug, Clone, Copy)]
pub(super) struct Dropped {
    pub(super) name: &'static str,
    /// Whether the real property inherits. The custom property is registered to match.
    pub(super) inherits: bool,
    pub(super) capability: Capability,
}

const fn dropped(name: &'static str, inherits: bool, capability: Capability) -> Dropped {
    Dropped {
        name,
        inherits,
        capability,
    }
}

/// Every property the engine rejects that Sparklemotion wants to keep. `css_shim::tests` checks that the
/// engine still rejects each one, so a Blitz upgrade that starts parsing one shows up there.
pub(super) const DROPPED: &[Dropped] = &[
    dropped("accent-color", true, Capability::AccentColor),
    dropped("field-sizing", false, Capability::FieldSizing),
    dropped("scroll-padding", false, Capability::ScrollPadding),
    dropped("scroll-padding-top", false, Capability::ScrollPadding),
    dropped("scroll-padding-right", false, Capability::ScrollPadding),
    dropped("scroll-padding-bottom", false, Capability::ScrollPadding),
    dropped("scroll-padding-left", false, Capability::ScrollPadding),
    dropped("scroll-padding-inline", false, Capability::ScrollPadding),
    dropped("scroll-padding-block", false, Capability::ScrollPadding),
    dropped(
        "scroll-padding-inline-start",
        false,
        Capability::ScrollPadding,
    ),
    dropped(
        "scroll-padding-inline-end",
        false,
        Capability::ScrollPadding,
    ),
    dropped(
        "scroll-padding-block-start",
        false,
        Capability::ScrollPadding,
    ),
    dropped("scroll-padding-block-end", false, Capability::ScrollPadding),
    dropped("scroll-margin", false, Capability::ScrollPadding),
    dropped("scroll-margin-top", false, Capability::ScrollPadding),
    dropped("scroll-margin-right", false, Capability::ScrollPadding),
    dropped("scroll-margin-bottom", false, Capability::ScrollPadding),
    dropped("scroll-margin-left", false, Capability::ScrollPadding),
    dropped("scroll-margin-inline", false, Capability::ScrollPadding),
    dropped("scroll-margin-block", false, Capability::ScrollPadding),
    dropped(
        "scroll-margin-inline-start",
        false,
        Capability::ScrollPadding,
    ),
    dropped("scroll-margin-inline-end", false, Capability::ScrollPadding),
    dropped(
        "scroll-margin-block-start",
        false,
        Capability::ScrollPadding,
    ),
    dropped("scroll-margin-block-end", false, Capability::ScrollPadding),
    dropped("scroll-snap-type", false, Capability::ScrollSnap),
    dropped("scroll-snap-align", false, Capability::ScrollSnap),
    dropped("scroll-snap-stop", false, Capability::ScrollSnap),
    dropped("scroll-timeline", false, Capability::ScrollDrivenAnimations),
    dropped(
        "scroll-timeline-name",
        false,
        Capability::ScrollDrivenAnimations,
    ),
    dropped(
        "scroll-timeline-axis",
        false,
        Capability::ScrollDrivenAnimations,
    ),
    dropped("view-timeline", false, Capability::ScrollDrivenAnimations),
    dropped(
        "view-timeline-name",
        false,
        Capability::ScrollDrivenAnimations,
    ),
    dropped(
        "view-timeline-axis",
        false,
        Capability::ScrollDrivenAnimations,
    ),
    dropped(
        "view-timeline-inset",
        false,
        Capability::ScrollDrivenAnimations,
    ),
    dropped("timeline-scope", false, Capability::ScrollDrivenAnimations),
    dropped("animation-range", false, Capability::ScrollDrivenAnimations),
    dropped("anchor-name", false, Capability::AnchorPositioning),
    dropped("anchor-scope", false, Capability::AnchorPositioning),
    dropped("position-anchor", false, Capability::AnchorPositioning),
    dropped("position-try", false, Capability::AnchorPositioning),
    dropped("position-try-order", false, Capability::AnchorPositioning),
    dropped("position-visibility", false, Capability::AnchorPositioning),
    dropped("text-wrap", true, Capability::TextWrap),
    dropped("text-wrap-style", true, Capability::TextWrap),
    dropped("app-region", false, Capability::AppRegion),
    dropped("-webkit-app-region", false, Capability::AppRegion),
];

/// Properties that take `anchor()` or `anchor-size()`. A declaration of one whose value uses
/// those functions moves to `--sparklemotion-<name>`, registered as not inheriting like the property.
/// A declaration of any other property that uses them moves too, but its custom property is
/// not registered, so it inherits.
const ANCHORED: &[&str] = &[
    "top",
    "right",
    "bottom",
    "left",
    "inset",
    "inset-block",
    "inset-inline",
    "inset-block-start",
    "inset-block-end",
    "inset-inline-start",
    "inset-inline-end",
    "width",
    "height",
    "min-width",
    "min-height",
    "max-width",
    "max-height",
    "block-size",
    "inline-size",
    "min-block-size",
    "min-inline-size",
    "max-block-size",
    "max-inline-size",
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "margin-block",
    "margin-inline",
    "margin-block-start",
    "margin-block-end",
    "margin-inline-start",
    "margin-inline-end",
];

/// Properties the engine parses but never applies (Stylo keeps them behind a Servo pref that is
/// off), with whether each inherits. The shim moves them like the dropped ones, so the view can
/// read what the author asked for; `@supports` keeps the engine's own answer.
pub(super) const IGNORED: &[(&str, bool)] = &[("appearance", false), ("-webkit-appearance", false)];

/// Whether the shim moves `name` (lowercase) though the engine parses it.
pub(super) fn ignored_property(name: &str) -> bool {
    IGNORED.iter().any(|(n, _)| *n == name)
}

/// The prefix of every property the shim moves.
pub(super) const MOVED_PREFIX: &str = "--sparklemotion-";

/// What a `::placeholder` rule's declarations are moved to: `--sparklemotion-placeholder-color` and so
/// on, on the field the rule now selects.
pub const PLACEHOLDER_PREFIX: &str = "--sparklemotion-placeholder-";

/// The colour an author gives a field's placeholder, registered as a colour so it computes
/// to `rgb()`.
pub const PLACEHOLDER_COLOR_PROPERTY: &str = "--sparklemotion-placeholder-color";

/// Where `background-clip: text` goes (see the walk): `text` on an element whose background is
/// cut to its glyphs. Not inherited, as `background-clip` is not.
pub const BACKGROUND_CLIP_PROPERTY: &str = "--sparklemotion-background-clip";

/// How many entries the shim writes to `background-clip` beside a clip to text.
///
/// No real background has a list this long, so while an element's computed `background-clip`
/// is this long, the clip to text the shim recorded is still the one the cascade chose.
pub const CLIP_TEXT_LAYERS: usize = 32;

/// The custom property author `font-variation-settings` moves to. Like the real property it
/// inherits, and a user-agent rule (see [`optical_sizing_css`]) composes the real one from it.
pub(super) const VARIATIONS_PROPERTY: &str = "--sparklemotion-font-variation-settings";

/// The `opsz` entry `font-optical-sizing` stands for: unset is `auto`, which the user-agent rule
/// turns into `"opsz"` at the font size; `none` holds `"spkl" 0`, an axis no font has, so the
/// list stays valid and sets nothing. Only the rules for [`OPTICAL_ATTRIBUTE`] write it.
pub(super) const OPTICAL_PROPERTY: &str = "--sparklemotion-opsz";

/// The attribute the engine mirrors an element's computed `font-optical-sizing` to, `auto` or
/// `none`, where it differs from the parent's. Stylo cascades the property (`var()` included);
/// Blitz never reads it.
pub const OPTICAL_ATTRIBUTE: &str = "data-sparklemotion-opsz";

/// The real `font-variation-settings` of every element: the `opsz` entry, then the author's
/// axes, whose own `opsz` comes later and so wins. `calc(1em / 1px)` is the element's font size
/// as a number, which is the optical size CSS Fonts 4 gives `font-optical-sizing: auto`.
pub(super) const COMPOSED_VARIATIONS: &str = "var(--sparklemotion-opsz,\"opsz\" calc(1em / 1px)),\
    var(--sparklemotion-font-variation-settings,var(--sparklemotion-opsz,\"opsz\" calc(1em / 1px)))";

/// A user-agent rule that applies `font-optical-sizing: auto`, which Blitz does not.
///
/// Every element's `font-variation-settings` is [`COMPOSED_VARIATIONS`]. Author
/// `font-variation-settings` moves to an inheriting custom property, so it still inherits and
/// overrides as the real one does, while the rule recomputes the font size on every element.
/// `font-optical-sizing` reaches the `opsz` entry through [`OPTICAL_ATTRIBUTE`].
///
/// ```
/// use sparklemotion::adapters::secondary::css_shim::optical_sizing_css;
///
/// assert!(optical_sizing_css().contains("calc(1em / 1px)"));
/// ```
#[must_use]
pub fn optical_sizing_css() -> String {
    format!(
        "*,::before,::after{{font-variation-settings:{COMPOSED_VARIATIONS}}}\
         [{OPTICAL_ATTRIBUTE}=none]{{{OPTICAL_PROPERTY}:\"spkl\" 0}}\
         [{OPTICAL_ATTRIBUTE}=auto]{{{OPTICAL_PROPERTY}:initial}}"
    )
}

/// The inline declarations `property: value` becomes, as the shim rewrites a stylesheet, so
/// `element.style.setProperty` lands where the stylesheet would have: a moved property under its
/// `--sparklemotion-*` name, `font-variation-settings` under its custom property (`normal` as `initial`),
/// and the `font` shorthand followed by its reset of the author's axes.
pub(super) fn inline_declarations(property: &str, value: &str) -> Vec<(String, String)> {
    let lower = property.to_ascii_lowercase();
    match lower.as_str() {
        "font-variation-settings" => {
            let value = if value.trim().eq_ignore_ascii_case("normal") {
                "initial"
            } else {
                value
            };
            vec![(VARIATIONS_PROPERTY.to_owned(), value.to_owned())]
        }
        "font" => vec![
            (lower, value.to_owned()),
            (VARIATIONS_PROPERTY.to_owned(), "initial".to_owned()),
            (
                "font-variation-settings".to_owned(),
                COMPOSED_VARIATIONS.to_owned(),
            ),
        ],
        _ => vec![(
            super::moved_property(property, value).unwrap_or_else(|| property.to_owned()),
            value.to_owned(),
        )],
    }
}

/// The inline properties to remove for `property`: itself and every name
/// [`inline_declarations`] may have written for it, whatever the value was.
pub(super) fn inline_names(property: &str) -> Vec<String> {
    let lower = property.to_ascii_lowercase();
    if lower.starts_with("--") {
        return vec![property.to_owned()];
    }
    let mut names = vec![lower.clone(), format!("{MOVED_PREFIX}{lower}")];
    match lower.as_str() {
        "font-variation-settings" => names.push(VARIATIONS_PROPERTY.to_owned()),
        // Removing a shorthand removes its longhands, `font-variation-settings` among them.
        "font" => names.extend([
            VARIATIONS_PROPERTY.to_owned(),
            "font-variation-settings".to_owned(),
        ]),
        _ => {}
    }
    names
}

/// The dropped property `name` (lowercase), if it is one.
pub(super) fn dropped_property(name: &str) -> Option<&'static Dropped> {
    DROPPED.iter().find(|d| d.name == name)
}

/// `@property` rules for every `--sparklemotion-*` name the shim can write.
///
/// Each inherits as the real property does. The engine adds them as a user-agent stylesheet, so they hold for
/// every author stylesheet and `style` attribute of the document.
#[must_use]
pub fn registration_css() -> String {
    let mut css = String::new();
    let rules = DROPPED
        .iter()
        .map(|d| (d.name, d.inherits))
        .chain(IGNORED.iter().copied())
        .chain(ANCHORED.iter().map(|name| (*name, false)));
    for (name, inherits) in rules {
        // A colour is registered as one, so its computed value reads back normalised (`rgb(..)`)
        // for the code that paints it. Writing to a String cannot fail.
        let _ignored = if name == "accent-color" {
            write!(
                css,
                "@property {MOVED_PREFIX}{name}{{syntax:\"auto | <color>\";inherits:{inherits};initial-value:auto}}"
            )
        } else {
            write!(
                css,
                "@property {MOVED_PREFIX}{name}{{syntax:\"*\";inherits:{inherits}}}"
            )
        };
    }
    // Universal syntax keeps the tokens, so `calc(1em / 1px)` is computed on each element that
    // inherits the value, not once where it was declared. Writing to a String cannot fail.
    for name in [VARIATIONS_PROPERTY, OPTICAL_PROPERTY] {
        let _ignored = write!(css, "@property {name}{{syntax:\"*\";inherits:true}}");
    }
    let _ignored = write!(
        css,
        "@property {BACKGROUND_CLIP_PROPERTY}{{syntax:\"*\";inherits:false}}"
    );
    let _ignored = write!(
        css,
        "@property {PLACEHOLDER_COLOR_PROPERTY}{{syntax:\"auto | <color>\";inherits:false;initial-value:auto}}"
    );
    css
}

/// True when the tokens left in `parser` call `anchor()` or `anchor-size()` at any depth.
pub(super) fn uses_anchor(parser: &mut Parser<'_>, depth: usize) -> bool {
    let mut found = false;
    while let Ok(token) = parser.next_including_whitespace_and_comments() {
        let nested = match token {
            Token::Function(name) => {
                if name.eq_ignore_ascii_case("anchor") || name.eq_ignore_ascii_case("anchor-size") {
                    found = true;
                }
                true
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => true,
            _ => false,
        };
        if nested && !found && depth < super::walk::MAX_DEPTH {
            let inner = parser.parse_nested_block(|inner| {
                Ok::<bool, cssparser::ParseError<()>>(uses_anchor(inner, depth + 1))
            });
            found = inner.unwrap_or(false);
        }
    }
    found
}

/// Whether the value text calls `anchor()` or `anchor-size()`.
pub(super) fn value_uses_anchor(value: &str) -> bool {
    let mut parser = Parser::new(value);
    uses_anchor(&mut parser, 0)
}

/// The capability an `@supports (name: value)` condition asks about, when the shim decides it.
/// `name` is lowercase. `None` leaves the answer to the engine.
pub(super) fn declaration_capability(name: &str, value: &str) -> Option<Capability> {
    if let Some(d) = dropped_property(name) {
        return Some(d.capability);
    }
    let lower = value.to_ascii_lowercase();
    let calls = |f: &str| lower.contains(f);
    match name {
        "animation-range-start" | "animation-range-end" => Some(Capability::ScrollDrivenAnimations),
        "animation-timeline" if calls("scroll(") || calls("view(") || calls("--") => {
            Some(Capability::ScrollDrivenAnimations)
        }
        "position-area" | "position-try-fallbacks" => Some(Capability::AnchorPositioning),
        "position" if lower.trim().ends_with("sticky") => Some(Capability::PositionSticky),
        "counter-increment" | "counter-reset" | "counter-set" => Some(Capability::Counters),
        "content" if calls("counter(") || calls("counters(") => Some(Capability::Counters),
        "container" | "container-type" | "container-name" => Some(Capability::ContainerQueries),
        _ if value_uses_anchor(value) => Some(Capability::AnchorPositioning),
        _ => None,
    }
}

/// Whether the engine rejects the declaration outright, so that once its capability is
/// implemented the shim must answer `@supports` true itself. Where the engine parses the
/// declaration, its own answer (which also checks the value) stands.
pub(super) fn engine_rejects(name: &str, value: &str) -> bool {
    dropped_property(name).is_some()
        || matches!(name, "container" | "container-type" | "container-name")
        || value_uses_anchor(value)
}

/// Every property the shim takes over from the engine: the dropped ones and the ignored ones.
pub(super) fn handled() -> impl Iterator<Item = &'static str> {
    DROPPED
        .iter()
        .map(|d| d.name)
        .chain(IGNORED.iter().map(|(n, _)| *n))
}
