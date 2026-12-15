//! Compile-time CSS syntax check for `<style>` blocks, `style` attributes and `css!`.
//!
//! The check finds what a browser would silently drop or misread: brackets that do not
//! match, a string or comment left open, a rule without a block, a declaration without a
//! colon or value, and bad string and URL tokens. It does not know property names or value
//! grammars; the engine and the CSS shim deal with those at run time.

use cssparser::{ParseError, ParseErrorKind, Parser, SourceLocation, Token};

use crate::css_properties::PROPERTIES;

/// What a piece of CSS is.
#[derive(Clone, Copy)]
pub(crate) enum CssKind {
    /// A stylesheet: rules and at-rules.
    Sheet,
    /// The declarations of a `style` attribute.
    Declarations,
}

/// A syntax error, at a line and column of the CSS text (both from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CssError {
    pub(crate) line: u32,
    pub(crate) column: u32,
    pub(crate) message: String,
}

impl std::fmt::Display for CssError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "CSS syntax error at line {}, column {}: {}",
            self.line, self.column, self.message
        )
    }
}

impl CssError {
    /// The message for an issue in the CSS of `literal`, starting with `label`.
    ///
    /// Stable Rust cannot point a diagnostic inside a string (`Literal::subspan` is
    /// nightly-only), so the underline covers the whole literal. The message names the issue's
    /// place in the source file instead, which terminals and editors make clickable. When that
    /// place cannot be known exactly (the toolchain gives no location, or escapes in a
    /// non-raw string shift the text), it names the line and column within the string.
    pub(crate) fn describe(&self, literal: &syn::LitStr, label: &str) -> String {
        source_place(literal, self.line, self.column).map_or_else(
            || {
                format!(
                    "{label} at line {}, column {} of the string: {}",
                    self.line, self.column, self.message
                )
            },
            |place| format!("{label} at {place}: {}", self.message),
        )
    }
}

/// `file:line:column` of the character at `line` and `column` (both from 1) of the literal's
/// text.
fn source_place(literal: &syn::LitStr, line: u32, column: u32) -> Option<String> {
    let start = literal_start(literal)?;
    place(&start, &literal.token().to_string(), line, column)
}

/// Where a literal starts in its file.
struct Start {
    file: String,
    /// From 1.
    line: usize,
    /// From 1, of the literal's first character (the `"` or `r`).
    column: usize,
}

/// The literal's place, from the compiler (`Span::line`, `column` and `file`, stable since
/// Rust 1.88). `None` outside a macro expansion, as in unit tests.
fn literal_start(literal: &syn::LitStr) -> Option<Start> {
    if !proc_macro::is_available() {
        return None;
    }
    let span = literal.span().unwrap();
    Some(Start {
        file: span.file(),
        line: span.line(),
        column: span.column(),
    })
}

/// `file:line:column` of the character at `line` and `column` (both from 1) of the text of the
/// literal written as `token`, which starts at `start`. `None` when escapes make the text
/// differ from the source.
fn place(start: &Start, token: &str, line: u32, column: u32) -> Option<String> {
    let raw = token.starts_with('r');
    if !raw && token.contains('\\') {
        return None;
    }
    // `"`, or `r"`, `r#"` and so on: what comes before the text.
    let opening = token.find('"')?.checked_add(1)?;
    let line = usize::try_from(line).ok()?;
    let column = usize::try_from(column).ok()?;
    let file_line = start.line.checked_add(line.checked_sub(1)?)?;
    let file_column = if line == 1 {
        start
            .column
            .checked_add(opening)?
            .checked_add(column)?
            .checked_sub(1)?
    } else {
        column
    };
    Some(format!("{}:{file_line}:{file_column}", start.file))
}

/// Checks `css` as `kind`. A syntax error is an error; property names the engine does not
/// know come back as warnings.
pub(crate) fn check(css: &str, kind: CssKind) -> Result<Vec<CssError>, CssError> {
    brackets(css)?;
    let mut parser = Parser::new(css);
    let mut found = Found {
        warnings: Vec::new(),
    };
    let result = match kind {
        CssKind::Sheet => rule_list(&mut parser, &mut found),
        CssKind::Declarations => declaration_list(&mut parser, &mut found, true),
    };
    result
        .map(|()| found.warnings)
        .map_err(|error| match error.kind {
            ParseErrorKind::Custom((location, message)) => at(location, message),
            ParseErrorKind::Basic(basic) => CssError {
                line: 1,
                column: 1,
                message: format!("{basic:?}"),
            },
        })
}

const fn at(location: SourceLocation, message: String) -> CssError {
    CssError {
        line: location.line.saturating_add(1),
        column: location.column,
        message,
    }
}

type Located = (SourceLocation, String);

type Checked = Result<(), ParseError<Located>>;

fn fail(location: SourceLocation, message: impl Into<String>) -> Checked {
    Err(ParseError::custom((location, message.into())))
}

/// Characters with the line and column of the last one taken.
struct Cursor<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: u32,
    column: u32,
}

impl Cursor<'_> {
    fn bump(&mut self) -> Option<char> {
        let c = self.chars.next()?;
        if c == '\n' {
            self.line += 1;
            self.column = 0;
        } else {
            self.column += 1;
        }
        Some(c)
    }

    const fn error(&self, message: String) -> CssError {
        CssError {
            line: self.line,
            column: self.column,
            message,
        }
    }

    /// Skips a comment whose `/` was just taken; the error points at the `/`.
    fn comment(&mut self) -> Result<(), CssError> {
        let start = self.error("this comment is never closed with `*/`".into());
        self.bump();
        let mut star = false;
        while let Some(c) = self.bump() {
            if star && c == '/' {
                return Ok(());
            }
            star = c == '*';
        }
        Err(start)
    }

    /// Skips a string whose opening `quote` was just taken.
    fn string(&mut self, quote: char) -> Result<(), CssError> {
        let start = self.error(format!("this string is never closed with `{quote}`"));
        while let Some(c) = self.bump() {
            match c {
                '\\' => {
                    self.bump();
                }
                '\n' => break,
                c if c == quote => return Ok(()),
                _ => {}
            }
        }
        Err(start)
    }
}

/// Brackets, strings and comments, by character, so an unclosed one is reported where it
/// opens: the tokenizer closes everything silently at the end of the input.
fn brackets(css: &str) -> Result<(), CssError> {
    let mut open: Vec<(char, u32, u32)> = Vec::new();
    let mut cursor = Cursor {
        chars: css.chars().peekable(),
        line: 1,
        column: 0,
    };
    while let Some(c) = cursor.bump() {
        match c {
            '\\' => {
                cursor.bump();
            }
            '/' if cursor.chars.peek() == Some(&'*') => cursor.comment()?,
            '"' | '\'' => cursor.string(c)?,
            '{' | '(' | '[' => open.push((c, cursor.line, cursor.column)),
            '}' | ')' | ']' => {
                let expected = match c {
                    '}' => '{',
                    ')' => '(',
                    _ => '[',
                };
                match open.pop() {
                    Some((o, _, _)) if o == expected => {}
                    Some((o, l, col)) => {
                        return Err(cursor.error(format!(
                            "`{c}` does not close the `{o}` opened at line {l}, column {col}"
                        )));
                    }
                    None => return Err(cursor.error(format!("`{c}` closes nothing"))),
                }
            }
            _ => {}
        }
    }
    open.pop().map_or(Ok(()), |(c, line, column)| {
        Err(CssError {
            line,
            column,
            message: format!("this `{c}` is never closed"),
        })
    })
}

/// How an item (a rule or declaration) ended.
enum End {
    Semicolon,
    Block,
    Eof,
}

/// Reads one item's tokens up to `;`, a `{}` block, or the end, checking nested functions
/// and brackets on the way. A block is left unread for the caller.
fn item<'i>(p: &mut Parser<'i>) -> Result<(Vec<Token<'i>>, End), ParseError<Located>> {
    let mut tokens = Vec::new();
    loop {
        let location = p.current_source_location();
        let Ok(token) = p.next() else {
            return Ok((tokens, End::Eof));
        };
        let token = token.clone();
        match token {
            Token::Semicolon => return Ok((tokens, End::Semicolon)),
            Token::CurlyBracketBlock => return Ok((tokens, End::Block)),
            Token::BadString(_) => {
                fail(location, "a string broken by a new line")?;
            }
            Token::BadUrl(_) => fail(location, "a `url(..)` that does not parse")?,
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock => {
                p.parse_nested_block(nested)?;
            }
            _ => {}
        }
        tokens.push(token);
    }
}

/// The inside of a function or bracket: any tokens, checked for bad ones.
fn nested(p: &mut Parser<'_>) -> Checked {
    loop {
        let location = p.current_source_location();
        let Ok(token) = p.next() else {
            return Ok(());
        };
        match token.clone() {
            Token::BadString(_) => fail(location, "a string broken by a new line")?,
            Token::BadUrl(_) => fail(location, "a `url(..)` that does not parse")?,
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => p.parse_nested_block(nested)?,
            _ => {}
        }
    }
}

/// What a pass over the rules collects: unknown property names, as warnings.
struct Found {
    warnings: Vec<CssError>,
}

impl Found {
    /// Notes `name` when it is not a known property. Custom properties and vendor-prefixed
    /// names pass.
    fn property(&mut self, location: SourceLocation, name: &str) {
        let lower = name.to_ascii_lowercase();
        if lower.starts_with('-') || PROPERTIES.binary_search(&lower.as_str()).is_ok() {
            return;
        }
        let hint =
            closest(&lower).map_or_else(String::new, |known| format!("; did you mean `{known}`?"));
        self.warnings.push(at(
            location,
            format!("`{name}` is not a CSS property{hint}"),
        ));
    }
}

/// The known property nearest to `name`, at most two edits away.
fn closest(name: &str) -> Option<&'static str> {
    PROPERTIES
        .iter()
        .map(|known: &&'static str| (edits(name, known), *known))
        .filter(|(distance, _)| *distance <= 2)
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, known)| known)
}

/// Levenshtein distance.
fn edits(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row.first().copied().unwrap_or(0);
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
        for (j, cb) in b.iter().enumerate() {
            let above = row.get(j + 1).copied().unwrap_or(0);
            let left = row.get(j).copied().unwrap_or(0);
            let value = (above + 1)
                .min(left + 1)
                .min(diagonal + usize::from(ca != *cb));
            diagonal = above;
            if let Some(slot) = row.get_mut(j + 1) {
                *slot = value;
            }
        }
    }
    row.last().copied().unwrap_or(0)
}

/// Rules, as in a stylesheet or a `@media` block at the top level.
fn rule_list(p: &mut Parser<'_>, found: &mut Found) -> Checked {
    loop {
        p.skip_whitespace();
        let location = p.current_source_location();
        let (tokens, end) = item(p)?;
        if let Some(Token::AtKeyword(name)) = tokens.first() {
            let name = name.to_string();
            at_rule(p, &name, &end, true, found)?;
            continue;
        }
        let tokens: Vec<_> = tokens
            .into_iter()
            .filter(|t| !matches!(t, Token::CDO | Token::CDC))
            .collect();
        match end {
            End::Block if tokens.is_empty() => fail(location, "a `{` block with no selector")?,
            End::Block => p.parse_nested_block(|p| declaration_list(p, found, true))?,
            End::Semicolon if tokens.is_empty() => fail(location, "a `;` outside any rule")?,
            End::Semicolon => fail(location, "expected `{` after the selector, found `;`")?,
            End::Eof if tokens.is_empty() => return Ok(()),
            End::Eof => fail(location, "a selector with no `{ .. }` block after it")?,
        }
    }
}

/// Declarations, with nested rules allowed (CSS nesting). `properties` is false for the
/// descriptors of `@font-face` and the like, whose names are not properties.
fn declaration_list(p: &mut Parser<'_>, found: &mut Found, properties: bool) -> Checked {
    loop {
        p.skip_whitespace();
        let location = p.current_source_location();
        let (tokens, end) = item(p)?;
        if let Some(Token::AtKeyword(name)) = tokens.first() {
            let name = name.to_string();
            at_rule(p, &name, &end, false, found)?;
            continue;
        }
        match end {
            End::Block if tokens.is_empty() => fail(location, "a `{` block with no selector")?,
            End::Block => p.parse_nested_block(|p| declaration_list(p, found, properties))?,
            End::Semicolon | End::Eof => {
                if let Some(name) = declaration(location, &tokens)?
                    && properties
                {
                    found.property(location, &name);
                }
                if matches!(end, End::Eof) {
                    return Ok(());
                }
            }
        }
    }
}

/// Checks one declaration and returns its name.
fn declaration(
    location: SourceLocation,
    tokens: &[Token<'_>],
) -> Result<Option<String>, ParseError<Located>> {
    let mut rest = tokens
        .iter()
        .filter(|t| !matches!(t, Token::WhiteSpace(_) | Token::Comment(_)));
    match (rest.next(), rest.next()) {
        (None, _) => Ok(None),
        (Some(Token::Ident(name)), Some(Token::Colon)) => {
            if rest.next().is_none() && !name.starts_with("--") {
                Err(ParseError::custom((
                    location,
                    format!("`{name}` has no value"),
                )))
            } else {
                Ok(Some(name.to_string()))
            }
        }
        (Some(Token::Ident(name)), _) => Err(ParseError::custom((
            location,
            format!("expected `:` after `{name}`; a declaration is written `{name}: value`"),
        ))),
        _ => Err(ParseError::custom((
            location,
            "expected a declaration such as `color: red`".to_owned(),
        ))),
    }
}

/// An at-rule whose prelude has been read. `top` is true in a rule list, false in a
/// declaration list.
fn at_rule(p: &mut Parser<'_>, name: &str, end: &End, top: bool, found: &mut Found) -> Checked {
    if !matches!(end, End::Block) {
        return Ok(());
    }
    let name = name.to_ascii_lowercase();
    let name = name
        .strip_prefix("-webkit-")
        .or_else(|| name.strip_prefix("-moz-"))
        .unwrap_or(&name);
    match name {
        "media" | "supports" | "container" | "layer" | "starting-style" | "scope" | "document" => {
            if top {
                p.parse_nested_block(|p| rule_list(p, found))
            } else {
                p.parse_nested_block(|p| declaration_list(p, found, true))
            }
        }
        "keyframes" => p.parse_nested_block(|p| rule_list(p, found)),
        "page" => p.parse_nested_block(|p| declaration_list(p, found, true)),
        "font-face"
        | "property"
        | "counter-style"
        | "font-palette-values"
        | "view-transition"
        | "position-try" => p.parse_nested_block(|p| declaration_list(p, found, false)),
        _ => p.parse_nested_block(nested),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(css: &str) -> Result<(), String> {
        check(css, CssKind::Sheet)
            .map(|warnings| assert_eq!(warnings, [], "{css}"))
            .map_err(|e| e.to_string())
    }

    #[test]
    fn unknown_properties_are_warnings_with_a_suggestion() {
        let css = ".a { colr: red; -webkit-thing: 1; --mine: 2; text-wrap: balance;\n  \
                   backgrnd: blue; zzzz: 1 }\n@font-face { font-display: swap }";
        let warnings = check(css, CssKind::Sheet).expect("parses");
        let messages: Vec<String> = warnings.iter().map(ToString::to_string).collect();
        assert_eq!(messages.len(), 3, "{messages:?}");
        assert!(
            messages[0].contains("`colr` is not a CSS property; did you mean `color`?"),
            "{}",
            messages[0]
        );
        assert!(messages[1].contains("line 2, column 3"), "{}", messages[1]);
        assert!(
            messages[1].contains("did you mean `background`?"),
            "{}",
            messages[1]
        );
        assert!(
            messages[2].ends_with("`zzzz` is not a CSS property"),
            "{}",
            messages[2]
        );
    }

    #[test]
    fn real_stylesheets_pass() {
        let css = r#"
            @import url("theme.css");
            :root { --gap: 8px; --empty: ; }
            .card { padding: var(--gap); color: rgb(0 0 0 / 50%) !important;
                &:hover { color: red }
                .title { font: bold 1rem/1.2 "Helvetica Neue", sans-serif }
                @media (width > 600px) { padding: 2rem; }
            }
            a:hover, a:focus-visible { outline: 2px solid; }
            @media (prefers-color-scheme: dark) { body { background: #111 } }
            @keyframes spin { from { rotate: 0deg } 50%, to { rotate: 360deg } }
            @font-face { font-family: X; src: url(x.woff2) format("woff2") }
            /* a comment */
            @layer base, components;
        "#;
        assert_eq!(sheet(css), Ok(()));
        assert_eq!(
            check("color: red; margin: 0 auto", CssKind::Declarations),
            Ok(Vec::new())
        );
    }

    #[test]
    fn broken_stylesheets_are_found_where_they_break() {
        let cases = [
            (
                ".a { color: red",
                "line 1, column 4: this `{` is never closed",
            ),
            (".a { color: red; }}", "`}` closes nothing"),
            (".a { color: (red] }", "does not close the `(`"),
            (".a { color red }", "expected `:` after `color`"),
            (".a { color: }", "`color` has no value"),
            (".a;", "expected `{` after the selector"),
            ("{ color: red }", "no selector"),
            (".a { content: 'open }", "this string is never closed"),
            ("/* open", "this comment is never closed"),
            (".a\n{\n  color: red;\n  margin\n}", "line 4, column 3"),
        ];
        for (css, expected) in cases {
            let error = sheet(css).expect_err(css);
            assert!(error.contains(expected), "{css:?}: {error}");
        }
    }
}

/// The golden pages' stylesheets are real CSS: the property check must not warn about them.
#[cfg(test)]
mod golden {
    use super::{CssKind, check};

    #[test]
    fn golden_pages_use_only_known_properties() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sparklemotion/tests/golden");
        let mut checked = 0;
        let mut unknown = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the golden pages exist") {
            let path = entry.expect("a directory entry").path();
            if path.extension().is_none_or(|e| e != "html") {
                continue;
            }
            let html = std::fs::read_to_string(&path).expect("a page");
            for block in html.split("<style>").skip(1) {
                let css = block.split("</style>").next().unwrap_or_default();
                let warnings = check(css, CssKind::Sheet)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                unknown.extend(
                    warnings
                        .into_iter()
                        .map(|w| format!("{}: {w}", path.display())),
                );
                checked += 1;
            }
        }
        assert!(checked > 3, "only {checked} style blocks");
        assert_eq!(unknown, Vec::<String>::new());
    }
}

#[cfg(test)]
mod places {
    use super::{Start, place};

    fn at(line: usize, column: usize) -> Start {
        Start {
            file: "src/page.rs".into(),
            line,
            column,
        }
    }

    #[test]
    fn a_place_in_the_text_is_a_place_in_the_file() {
        // `r#"` is 3 characters, so the text's first character is at column 10 + 3.
        assert_eq!(
            place(&at(4, 10), r##"r#"a { color: red"#"##, 1, 3).as_deref(),
            Some("src/page.rs:4:15")
        );
        assert_eq!(
            place(&at(4, 10), "\"a {\n  b }\"", 1, 1).as_deref(),
            Some("src/page.rs:4:11")
        );
        // Line 2 of the text is the next line of the file, column for column.
        assert_eq!(
            place(&at(4, 10), "\"a {\n  b }\"", 2, 3).as_deref(),
            Some("src/page.rs:5:3")
        );
    }

    #[test]
    fn escapes_leave_the_place_unknown() {
        assert_eq!(place(&at(1, 1), r#""a {\n b }""#, 2, 2), None);
        assert!(place(&at(1, 1), r##"r#"a { content: "\"" }"#"##, 1, 1).is_some());
    }
}
