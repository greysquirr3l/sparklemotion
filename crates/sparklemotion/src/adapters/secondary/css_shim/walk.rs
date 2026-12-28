//! The walk over one stylesheet or `style` attribute.
//!
//! It splits each block into statements the way CSS Syntax does: an at-rule, a style rule
//! (a prelude and a `{}` block), or a declaration (up to `;` or the end of the block). A
//! statement that starts like a declaration but meets a `{}` block is a nested style rule
//! (`a:hover { }` inside a rule), unless it declares a custom property, whose value may hold
//! braces. Each statement is then handed to the rewrite that applies to it. The walk reads
//! tokens with the `cssparser` tokenizer Stylo uses, so Sparklemotion and the engine agree on where every
//! token starts and ends, and the result is a list of byte-range edits of the original text.

use std::cell::Cell;

use cssparser::{ParseError, Parser, Token};

use super::conditions;
use super::edit::{Edit, apply_within};
use super::extract::{self, Collect};
use super::properties::{MOVED_PREFIX, dropped_property, value_uses_anchor};
use super::report::{
    Diagnostic, DiagnosticKind, ExtractedKind, ExtractedRule, KeyframesRule, Severity, ShimFeature,
    ShimFeatures, SourceLocation,
};
use super::selectors;
use super::{ShimEnvironment, ShimLimits};

/// Blocks nested deeper than this are passed through without rewriting. The engine's own CSS
/// limits refuse a stylesheet nested this deep before it is used, so the cap only bounds the
/// recursion here.
pub(super) const MAX_DEPTH: usize = 64;

/// Diagnostics kept per stylesheet. A hostile sheet could otherwise make one per rule.
const MAX_DIAGNOSTICS: usize = 64;

/// What the statements of a block can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Body {
    /// The top of a stylesheet, or a group rule at that level: rules only.
    Rules,
    /// A style rule's block, or a group rule inside one: declarations and nested rules.
    Mixed,
    /// The block of `@keyframes`: keyframe selectors, whose blocks hold declarations.
    Keyframes,
    /// A `style` attribute or a keyframe: declarations only.
    Declarations,
}

/// What the walk found.
#[derive(Debug, Default)]
pub(super) struct Walked {
    pub(super) edits: Vec<Edit>,
    pub(super) media_dependent: bool,
    pub(super) extracted: Vec<ExtractedRule>,
    pub(super) keyframes: Vec<KeyframesRule>,
    /// What the stylesheet asks of Sparklemotion beyond what the engine runs.
    pub(super) features: ShimFeatures,
    pub(super) diagnostics: Vec<Diagnostic>,
}

struct Walker<'a> {
    css: &'a str,
    env: ShimEnvironment,
    max_depth: usize,
    max_rules: usize,
    max_rewrites: usize,
    rules: usize,
    /// No more rewrites: the rewrite or rule limit was reached.
    frozen: bool,
    walked: Walked,
    /// The preludes of the style rules around the current block, outermost first.
    selectors: Vec<(usize, usize)>,
    /// The headers of the group rules around the current block, outermost first.
    conditions: Vec<(usize, usize)>,
    /// Inside a `::placeholder` rule, whose declarations style the placeholder, not the field.
    in_placeholder: bool,
}

/// Walks `css` as a block of `body` statements.
pub(super) fn run(css: &str, env: ShimEnvironment, limits: &ShimLimits, body: Body) -> Walked {
    let mut walker = Walker {
        css,
        env,
        max_depth: limits.max_nesting_depth.min(MAX_DEPTH),
        max_rules: limits.max_rules,
        max_rewrites: limits.max_rewrites,
        rules: 0,
        frozen: false,
        in_placeholder: false,
        walked: Walked::default(),
        selectors: Vec::new(),
        conditions: Vec::new(),
    };
    let mut parser = Parser::new(css);
    walker.block(&mut parser, 0, body);
    let mut found = walker.walked;
    found.edits.sort_by_key(|e| (e.start, e.end));
    found
}

/// Where a declaration value names the `text` keyword (outside functions and blocks), and in
/// which of its comma-separated layers.
struct TextScan {
    /// The byte range of each `text`, in the value.
    keywords: Vec<(usize, usize)>,
    /// The layers, from 0, that name it.
    text_layers: Vec<usize>,
    /// How many layers the value has.
    layers: usize,
    /// The last box keyword of each layer: its clip, in `background` and `background-clip`.
    boxes: Vec<Option<&'static str>>,
}

fn text_keywords(value: &str) -> TextScan {
    let mut parser = Parser::new(value);
    let mut scan = TextScan {
        keywords: Vec::new(),
        text_layers: Vec::new(),
        layers: 1,
        boxes: vec![None],
    };
    loop {
        let start = parser.position().byte_index();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        match &token {
            Token::Ident(name) if name.eq_ignore_ascii_case("text") => {
                scan.keywords.push((start, parser.position().byte_index()));
                let layer = scan.layers.saturating_sub(1);
                if !scan.text_layers.contains(&layer) {
                    scan.text_layers.push(layer);
                }
            }
            Token::Ident(name) => {
                let named = ["border-box", "padding-box", "content-box"]
                    .into_iter()
                    .find(|b| name.eq_ignore_ascii_case(b));
                if let Some(found) = named
                    && let Some(slot) = scan.boxes.last_mut()
                {
                    *slot = Some(found);
                }
            }
            Token::Comma => {
                scan.layers = scan.layers.saturating_add(1);
                scan.boxes.push(None);
            }
            open if opens_block(open) && !skip_block(&mut parser) => break,
            _ => {}
        }
    }
    scan
}

/// True for a token that opens a block: `(`, `[`, `{` or a function.
pub(super) const fn opens_block(token: &Token<'_>) -> bool {
    matches!(
        token,
        Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock
    )
}

/// Reads past the block the parser has just opened. Until a block is read, the parser's
/// position stays inside it, so an offset taken before the next token would land in the block;
/// every walk reads blocks it does not enter with this, so its offsets always fall between
/// tokens. Reading is iterative inside the parser, so a deeply nested block costs no stack.
pub(super) fn skip_block(parser: &mut Parser<'_>) -> bool {
    parser
        .parse_nested_block(|inner| {
            while inner.next_including_whitespace_and_comments().is_ok() {}
            Ok::<(), ParseError<()>>(())
        })
        .is_ok()
}

/// A token that CSS cannot recover from inside a rule.
const fn is_bad(token: &Token<'_>) -> bool {
    matches!(
        token,
        Token::BadString(_)
            | Token::BadUrl(_)
            | Token::CloseParenthesis
            | Token::CloseSquareBracket
            | Token::CloseCurlyBracket
    )
}

impl Walker<'_> {
    fn note(&mut self, kind: DiagnosticKind, at: usize) {
        let once = matches!(
            kind,
            DiagnosticKind::RewriteLimit | DiagnosticKind::RuleLimit | DiagnosticKind::NestingLimit
        );
        let seen = || self.walked.diagnostics.iter().any(|d| d.kind == kind);
        if self.walked.diagnostics.len() >= MAX_DIAGNOSTICS || (once && seen()) {
            return;
        }
        self.walked.diagnostics.push(Diagnostic {
            severity: Severity::Warning,
            kind,
            location: SourceLocation::of(self.css, at),
        });
    }

    /// Records an edit unless the rewrite budget is spent. Returns whether it was recorded.
    fn edit(&mut self, edit: Edit) -> bool {
        if self.frozen {
            return false;
        }
        if self.walked.edits.len() >= self.max_rewrites {
            self.frozen = true;
            self.note(DiagnosticKind::RewriteLimit, edit.start);
            return false;
        }
        self.walked.edits.push(edit);
        true
    }

    fn block(&mut self, parser: &mut Parser<'_>, depth: usize, body: Body) {
        loop {
            let start = parser.position().byte_index();
            let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
                return;
            };
            match token {
                Token::WhiteSpace(_) | Token::Comment(_) | Token::Semicolon => {}
                // A rule with an empty prelude, which the engine drops.
                Token::CurlyBracketBlock => {
                    skip_block(parser);
                }
                Token::CDO | Token::CDC if body == Body::Rules => {}
                Token::AtKeyword(name) => self.at_rule(parser, depth, body, start, &name),
                first => {
                    let first_end = parser.position().byte_index();
                    if opens_block(&first) {
                        skip_block(parser);
                    }
                    self.statement(parser, depth, body, (start, first_end), &first);
                }
            }
        }
    }

    /// A statement that is not an at-rule. `first` spans its first token.
    fn statement(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        body: Body,
        first: (usize, usize),
        first_token: &Token<'_>,
    ) {
        let name = match first_token {
            Token::Ident(name) => Some(name.to_string()),
            _ => None,
        };
        let mut bad = is_bad(first_token);
        let mut colon_end = None;
        let mut significant = 0_usize;
        loop {
            let at = parser.position().byte_index();
            let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
                self.declaration(body, name.as_deref(), first, colon_end, at, bad);
                return;
            };
            match token {
                Token::Semicolon => {
                    self.declaration(body, name.as_deref(), first, colon_end, at, bad);
                    return;
                }
                Token::CurlyBracketBlock => {
                    let custom =
                        colon_end.is_some() && name.as_deref().is_some_and(|n| n.starts_with("--"));
                    if !custom {
                        self.rule(parser, depth, body, (first.0, at), bad);
                        return;
                    }
                    skip_block(parser);
                }
                Token::WhiteSpace(_) | Token::Comment(_) => {}
                other => {
                    if significant == 0 && name.is_some() && matches!(other, Token::Colon) {
                        colon_end = Some(parser.position().byte_index());
                    }
                    significant = significant.saturating_add(1);
                    bad |= is_bad(&other);
                    if opens_block(&other) {
                        skip_block(parser);
                    }
                }
            }
        }
    }

    /// A declaration from `name` to `end`: a dropped property, or one whose value calls
    /// `anchor()`, moves to `--sparklemotion-<name>` with its value as written.
    fn declaration(
        &mut self,
        body: Body,
        name: Option<&str>,
        name_span: (usize, usize),
        colon_end: Option<usize>,
        end: usize,
        bad: bool,
    ) {
        if !matches!(body, Body::Mixed | Body::Declarations) {
            return;
        }
        let (Some(name), Some(colon_end)) = (name, colon_end) else {
            return;
        };
        if bad {
            self.note(DiagnosticKind::UnparseableRule, name_span.0);
            return;
        }
        if name.starts_with("--") {
            return;
        }
        let lower = name.to_ascii_lowercase();
        if self.in_placeholder {
            // The rule now selects the field; its declarations style the placeholder.
            self.edit(Edit::owned(
                name_span.0,
                name_span.1,
                format!("{}{lower}", super::properties::PLACEHOLDER_PREFIX),
            ));
            return;
        }
        let value = self.css.get(colon_end..end).unwrap_or_default();
        if self.env.quirks {
            // In quirks mode a length without a unit and a colour without a hash are read
            // as values, which the shim writes out as the browser's parser would have read
            // them.
            for edit in super::quirks::value_edits(&lower, value, colon_end) {
                self.edit(edit);
            }
        }
        if super::properties::declaration_capability(&lower, value)
            == Some(super::Capability::ScrollDrivenAnimations)
        {
            self.walked.features.insert(ShimFeature::ScrollDriven);
            // The engine would run an animation with a duration on the clock too, and an
            // animation outranks the overrides Sparklemotion writes. With no duration it skips the
            // animation, which spans its whole range whatever its duration says.
            if lower == "animation-timeline" {
                self.edit(Edit::fixed(end, end, ";animation-duration:0s"));
            }
        }
        if super::properties::declaration_capability(&lower, value)
            == Some(super::Capability::ScrollSnap)
        {
            self.walked.features.insert(ShimFeature::ScrollSnap);
        }
        if matches!(lower.as_str(), "transition" | "transition-behavior")
            && value.to_ascii_lowercase().contains("allow-discrete")
        {
            self.walked.features.insert(ShimFeature::AllowDiscrete);
        }
        if matches!(lower.as_str(), "transition" | "transition-property") {
            let value = value.to_ascii_lowercase();
            if ["opacity", "transform", "translate", "scale", "rotate"]
                .iter()
                .any(|p| value.contains(p))
            {
                self.walked.features.insert(ShimFeature::Bindable);
            }
        }
        if self.font_variation(&lower, name_span, colon_end, end)
            || self.background_clip(&lower, name_span, colon_end, end)
        {
            return;
        }
        let moves = dropped_property(&lower).is_some()
            || super::properties::ignored_property(&lower)
            || self.css.get(colon_end..end).is_some_and(value_uses_anchor);
        if moves {
            self.edit(Edit::owned(
                name_span.0,
                name_span.1,
                format!("{MOVED_PREFIX}{lower}"),
            ));
        }
    }

    /// `background-clip`, `-webkit-background-clip` and the `background` shorthand. True when
    /// the declaration was one of them.
    ///
    /// Stylo's servo build has no `text` value, so it drops a declaration that names it and
    /// the background paints as a block. A declaration whose value has the `text` keyword gains
    /// `--sparklemotion-background-clip` with one entry per layer, `text` or not, for the display list
    /// builder, so `padding-box, text` clips only the second layer to text. `background` keeps
    /// the rest of its value for the engine, without `text`.
    ///
    /// It also sets the real `background-clip` to the layers' boxes (`text` standing for
    /// `border-box`, the box the text clip is drawn over), repeated to
    /// [`CLIP_TEXT_LAYERS`](super::properties::CLIP_TEXT_LAYERS) entries: a list no real
    /// background has. Any later `background` or `background-clip` that wins the cascade, from
    /// any stylesheet or `style` attribute, replaces that list, and the builder clips to text
    /// only while it is still there. So other declarations need no rewrite.
    fn background_clip(
        &mut self,
        lower: &str,
        name_span: (usize, usize),
        colon_end: usize,
        end: usize,
    ) -> bool {
        use super::properties::{BACKGROUND_CLIP_PROPERTY, CLIP_TEXT_LAYERS};
        let shorthand = match lower {
            "background-clip" | "-webkit-background-clip" => false,
            "background" => true,
            _ => return false,
        };
        let raw = self.css.get(colon_end..end).unwrap_or_default();
        let scan = text_keywords(raw);
        if scan.keywords.is_empty() {
            return true;
        }
        self.walked.features.insert(ShimFeature::BackgroundClipText);
        let (_, important) = extract::split_important(raw.trim());
        let important = if important { "!important" } else { "" };
        let boxes: Vec<&str> = (0..CLIP_TEXT_LAYERS)
            .map(|i| {
                let layer = i.checked_rem(scan.layers).unwrap_or(0);
                if scan.text_layers.contains(&layer) {
                    "border-box"
                } else {
                    scan.boxes
                        .get(layer)
                        .copied()
                        .flatten()
                        .unwrap_or("border-box")
                }
            })
            .collect();
        let clip = boxes.join(",");
        if shorthand {
            for &(start, stop) in &scan.keywords {
                self.edit(Edit::fixed(colon_end + start, colon_end + stop, ""));
            }
            self.edit(Edit::owned(
                end,
                end,
                format!(";background-clip:{clip}{important}"),
            ));
        } else {
            // The prefixed name may be one Stylo does not know.
            if lower == "-webkit-background-clip" {
                self.edit(Edit::fixed(name_span.0, name_span.1, "background-clip"));
            }
            self.edit(Edit::owned(colon_end, end, format!("{clip}{important}")));
        }
        let layers: Vec<&str> = (0..scan.layers)
            .map(|layer| {
                if scan.text_layers.contains(&layer) {
                    "text"
                } else {
                    "border-box"
                }
            })
            .collect();
        self.edit(Edit::owned(
            end,
            end,
            format!(
                ";{BACKGROUND_CLIP_PROPERTY}:{}{important}",
                layers.join(",")
            ),
        ));
        true
    }

    /// The declarations behind `font-optical-sizing: auto` (see
    /// [`optical_sizing_css`](super::properties::optical_sizing_css)). True when the declaration
    /// was one of them.
    ///
    /// - `font-variation-settings` moves to its custom property; `normal` becomes `initial`,
    ///   which leaves only the `opsz` entry, because `"opsz" 20, normal` is not a valid list.
    /// - `font-optical-sizing` stays for Stylo, which cascades it (`var()` included); the walk
    ///   only notes that the document uses it, so the engine mirrors its computed value after
    ///   each cascade.
    /// - The `font` shorthand resets the author's axes, which here means resetting their custom
    ///   property and writing the composed value again, since the shorthand set the real one to
    ///   `normal`. Its reset of `font-optical-sizing` reaches the mirror through Stylo.
    fn font_variation(
        &mut self,
        lower: &str,
        name_span: (usize, usize),
        colon_end: usize,
        end: usize,
    ) -> bool {
        use super::properties::{COMPOSED_VARIATIONS, VARIATIONS_PROPERTY};
        let (value, important) =
            extract::split_important(self.css.get(colon_end..end).unwrap_or_default().trim());
        let important = if important { "!important" } else { "" };
        match lower {
            "font-variation-settings" => {
                self.edit(Edit::fixed(name_span.0, name_span.1, VARIATIONS_PROPERTY));
                if value.eq_ignore_ascii_case("normal") {
                    self.edit(Edit::owned(colon_end, end, format!("initial{important}")));
                }
                true
            }
            "font-optical-sizing" => {
                self.walked.features.insert(ShimFeature::OpticalSizing);
                true
            }
            "font" => {
                self.edit(Edit::owned(
                    end,
                    end,
                    format!(
                        ";{VARIATIONS_PROPERTY}:initial{important};\
                         font-variation-settings:{COMPOSED_VARIATIONS}{important}"
                    ),
                ));
                // The shorthand itself stays for the engine.
                false
            }
            _ => false,
        }
    }

    /// A style rule whose prelude spans `prelude` and whose block is next in the parser.
    fn rule(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        body: Body,
        prelude: (usize, usize),
        bad: bool,
    ) {
        self.rules = self.rules.saturating_add(1);
        if self.rules > self.max_rules && !self.frozen {
            self.frozen = true;
            self.note(DiagnosticKind::RuleLimit, prelude.0);
        }
        match body {
            // A block where only declarations belong is invalid; the engine drops it.
            Body::Declarations => {
                skip_block(parser);
                return;
            }
            Body::Keyframes => {
                self.descend(parser, depth, Body::Declarations, prelude.0);
                return;
            }
            Body::Rules | Body::Mixed => {}
        }
        if bad {
            self.note(DiagnosticKind::UnparseableRule, prelude.0);
        } else if let Some(text) = self.css.get(prelude.0..prelude.1) {
            let mut found = Vec::new();
            selectors::find(text, prelude.0, &mut found);
            for f in found {
                self.edit(Edit::fixed(f.start, f.end, f.mirrored.selector));
            }
        }
        let placeholder = !bad && self.placeholder_selectors(prelude);
        let outer = self.in_placeholder;
        self.in_placeholder = outer || placeholder;
        self.selectors.push(prelude);
        self.descend(parser, depth, Body::Mixed, prelude.0);
        self.selectors.pop();
        self.in_placeholder = outer;
    }

    /// Takes `::placeholder` (and its `-webkit-` and `-moz-` forms) out of a rule's selectors,
    /// so the rule applies to the field, whose declarations are then moved to
    /// `--sparklemotion-placeholder-*`. Blitz never computes `::placeholder` styles, so the rule would
    /// otherwise do nothing. True when the prelude had one.
    fn placeholder_selectors(&mut self, prelude: (usize, usize)) -> bool {
        const PSEUDO: [&str; 3] = [
            "::-webkit-input-placeholder",
            "::-moz-placeholder",
            "::placeholder",
        ];
        let Some(text) = self.css.get(prelude.0..prelude.1) else {
            return false;
        };
        let lower = text.to_ascii_lowercase();
        let mut found = false;
        let mut from = 0;
        while let Some((at, name)) = PSEUDO
            .iter()
            .filter_map(|p| lower.get(from..)?.find(p).map(|i| (from + i, *p)))
            .min_by_key(|(at, _)| *at)
        {
            from = at + name.len();
            // A longer name that starts the same (`::placeholder-shown`) is another pseudo.
            let ends = lower
                .get(from..)
                .and_then(|rest| rest.chars().next())
                .is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()));
            if ends {
                let start = prelude.0 + at;
                self.edit(Edit::fixed(start, start + name.len(), ""));
                found = true;
            }
        }
        found
    }

    /// Walks the `{}` block the parser is at. Past the depth cap it is passed through.
    fn descend(&mut self, parser: &mut Parser<'_>, depth: usize, body: Body, at: usize) {
        if depth.saturating_add(1) >= self.max_depth {
            self.note(DiagnosticKind::NestingLimit, at);
            skip_block(parser);
            return;
        }
        let read = parser.parse_nested_block(|inner| {
            self.block(inner, depth + 1, body);
            Ok::<(), ParseError<()>>(())
        });
        if read.is_err() {
            self.note(DiagnosticKind::UnparseableRule, at);
        }
    }

    fn at_rule(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        body: Body,
        start: usize,
        name: &str,
    ) {
        let prelude_start = parser.position().byte_index();
        let mut bad = false;
        let (prelude_end, has_block) = loop {
            let at = parser.position().byte_index();
            match parser.next_including_whitespace_and_comments() {
                Err(_) | Ok(Token::Semicolon) => break (at, false),
                Ok(Token::CurlyBracketBlock) => break (at, true),
                Ok(token) => {
                    bad |= is_bad(token);
                    if opens_block(token) {
                        skip_block(parser);
                    }
                }
            }
        };
        if !has_block {
            return;
        }
        let group = match body {
            Body::Rules => Some(Body::Rules),
            Body::Mixed => Some(Body::Mixed),
            Body::Keyframes | Body::Declarations => None,
        };
        let header = (start, prelude_end);
        let prelude = (prelude_start, prelude_end);
        match name.to_ascii_lowercase().as_str() {
            kind @ ("media" | "supports") => {
                if bad {
                    self.note(DiagnosticKind::UnparseableRule, start);
                } else {
                    self.condition(kind == "media", prelude);
                }
                self.group(parser, depth, group, header);
            }
            "layer" | "scope" => self.group(parser, depth, group, header),
            "starting-style" => {
                self.extract(parser, depth, group, start, ExtractedKind::StartingStyle);
            }
            "container" => {
                let condition = self
                    .css
                    .get(prelude.0..prelude.1)
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
                self.extract(
                    parser,
                    depth,
                    group,
                    start,
                    ExtractedKind::Container { condition },
                );
            }
            "keyframes" | "-webkit-keyframes" if group.is_some() => {
                let name = self.css.get(prelude.0..prelude.1).unwrap_or_default();
                self.report_keyframes(parser, depth, name, start);
                self.descend(parser, depth, Body::Keyframes, start);
            }
            // Any other block (`@font-face`, `@property`, `@page`, unknown rules) is passed
            // through.
            _ => {
                skip_block(parser);
            }
        }
    }

    /// Rewrites the decided leaves of an `@media` or `@supports` prelude.
    fn condition(&mut self, media: bool, prelude: (usize, usize)) {
        let Some(text) = self.css.get(prelude.0..prelude.1) else {
            return;
        };
        let rewritten = if media {
            conditions::media(text, prelude.0, self.env.media)
        } else {
            conditions::supports(text, prelude.0, self.env.capabilities)
        };
        self.walked.media_dependent |= rewritten.media_dependent;
        for edit in rewritten.edits {
            self.edit(edit);
        }
    }

    /// The block of a group rule, read like the block it sits in.
    fn group(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        group: Option<Body>,
        header: (usize, usize),
    ) {
        let Some(body) = group else {
            skip_block(parser);
            return;
        };
        self.conditions.push(header);
        self.descend(parser, depth, body, header.0);
        self.conditions.pop();
    }

    /// Records the keyframes of a `@keyframes` block, leaving the parser where it was so the
    /// block is then walked (and rewritten) as before.
    fn report_keyframes(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        name: &str,
        start: usize,
    ) {
        let name = name
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_owned();
        if name.is_empty() {
            return;
        }
        let conditions = self
            .conditions
            .iter()
            .map(|(s, e)| {
                apply_within(self.css, *s, *e, &self.walked.edits)
                    .trim()
                    .to_owned()
            })
            .collect();
        let with = Collect {
            css: self.css,
            max_depth: self.max_depth.saturating_sub(depth),
            incomplete: Cell::new(false),
        };
        let mut frames = Vec::new();
        let state = parser.state();
        let read = parser.parse_nested_block(|inner| {
            extract::collect(inner, &with, &mut Vec::new(), 0, &mut frames);
            Ok::<(), ParseError<()>>(())
        });
        parser.reset(&state);
        if read.is_err() || with.incomplete.get() {
            self.note(DiagnosticKind::NestingLimit, start);
        }
        let owned = ["opacity", "transform", "translate", "rotate", "scale"];
        if frames.iter().any(|f| {
            f.declarations
                .iter()
                .any(|d| owned.contains(&d.name.as_str()))
        }) {
            self.walked.features.insert(ShimFeature::Bindable);
        }
        self.walked.keyframes.push(KeyframesRule {
            name,
            conditions,
            frames,
            location: SourceLocation::of(self.css, start),
        });
    }

    /// Takes an at-rule out of the stylesheet and records what it held.
    fn extract(
        &mut self,
        parser: &mut Parser<'_>,
        depth: usize,
        group: Option<Body>,
        start: usize,
        kind: ExtractedKind,
    ) {
        if group.is_none() {
            skip_block(parser);
            return;
        }
        let mut path: Vec<String> = self
            .selectors
            .iter()
            .map(|(s, e)| extract::rewritten_selector(self.css.get(*s..*e).unwrap_or_default()))
            .collect();
        let conditions = self
            .conditions
            .iter()
            .map(|(s, e)| {
                apply_within(self.css, *s, *e, &self.walked.edits)
                    .trim()
                    .to_owned()
            })
            .collect();
        let with = Collect {
            css: self.css,
            max_depth: self.max_depth.saturating_sub(depth),
            incomplete: Cell::new(false),
        };
        let mut styles = Vec::new();
        let read = parser.parse_nested_block(|inner| {
            extract::collect(inner, &with, &mut path, 0, &mut styles);
            Ok::<(), ParseError<()>>(())
        });
        if read.is_err() || with.incomplete.get() {
            self.note(DiagnosticKind::NestingLimit, start);
        }
        let end = parser.position().byte_index();
        // Past the rewrite limit the rule stays in the text, where the engine ignores it; it is
        // still reported, so Sparklemotion can implement it.
        self.edit(Edit::fixed(start, end, ""));
        self.walked.extracted.push(ExtractedRule {
            kind,
            conditions,
            styles,
            location: SourceLocation::of(self.css, start),
        });
    }
}
