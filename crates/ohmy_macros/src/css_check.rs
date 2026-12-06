//! Compile-time CSS syntax check for `<style>` blocks, `style` attributes and `css!`.
//!
//! The check finds what a browser would silently drop or misread: brackets that do not
//! match, a string or comment left open, a rule without a block, a declaration without a
//! colon or value, and bad string and URL tokens. It does not know property names or value
//! grammars; the engine and the CSS shim deal with those at run time.

use cssparser::{ParseError, ParseErrorKind, Parser, SourceLocation, Token};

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

/// Checks `css` as `kind`.
pub(crate) fn check(css: &str, kind: CssKind) -> Result<(), CssError> {
    brackets(css)?;
    let mut parser = Parser::new(css);
    let result = match kind {
        CssKind::Sheet => rule_list(&mut parser),
        CssKind::Declarations => declaration_list(&mut parser),
    };
    result.map_err(|error| match error.kind {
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

/// Rules, as in a stylesheet or a `@media` block at the top level.
fn rule_list(p: &mut Parser<'_>) -> Checked {
    loop {
        p.skip_whitespace();
        let location = p.current_source_location();
        let (tokens, end) = item(p)?;
        if let Some(Token::AtKeyword(name)) = tokens.first() {
            let name = name.to_string();
            at_rule(p, &name, &end, true)?;
            continue;
        }
        let tokens: Vec<_> = tokens
            .into_iter()
            .filter(|t| !matches!(t, Token::CDO | Token::CDC))
            .collect();
        match end {
            End::Block if tokens.is_empty() => fail(location, "a `{` block with no selector")?,
            End::Block => p.parse_nested_block(declaration_list)?,
            End::Semicolon if tokens.is_empty() => fail(location, "a `;` outside any rule")?,
            End::Semicolon => fail(location, "expected `{` after the selector, found `;`")?,
            End::Eof if tokens.is_empty() => return Ok(()),
            End::Eof => fail(location, "a selector with no `{ .. }` block after it")?,
        }
    }
}

/// Declarations, with nested rules allowed (CSS nesting).
fn declaration_list(p: &mut Parser<'_>) -> Checked {
    loop {
        p.skip_whitespace();
        let location = p.current_source_location();
        let (tokens, end) = item(p)?;
        if let Some(Token::AtKeyword(name)) = tokens.first() {
            let name = name.to_string();
            at_rule(p, &name, &end, false)?;
            continue;
        }
        match end {
            End::Block if tokens.is_empty() => fail(location, "a `{` block with no selector")?,
            End::Block => p.parse_nested_block(declaration_list)?,
            End::Semicolon | End::Eof => {
                declaration(location, &tokens)?;
                if matches!(end, End::Eof) {
                    return Ok(());
                }
            }
        }
    }
}

fn declaration(location: SourceLocation, tokens: &[Token<'_>]) -> Checked {
    let mut rest = tokens
        .iter()
        .filter(|t| !matches!(t, Token::WhiteSpace(_) | Token::Comment(_)));
    match (rest.next(), rest.next()) {
        (None, _) => Ok(()),
        (Some(Token::Ident(name)), Some(Token::Colon)) => {
            if rest.next().is_none() && !name.starts_with("--") {
                fail(location, format!("`{name}` has no value"))
            } else {
                Ok(())
            }
        }
        (Some(Token::Ident(name)), _) => fail(
            location,
            format!("expected `:` after `{name}`; a declaration is written `{name}: value`"),
        ),
        _ => fail(location, "expected a declaration such as `color: red`"),
    }
}

/// An at-rule whose prelude has been read. `top` is true in a rule list, false in a
/// declaration list.
fn at_rule(p: &mut Parser<'_>, name: &str, end: &End, top: bool) -> Checked {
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
                p.parse_nested_block(rule_list)
            } else {
                p.parse_nested_block(declaration_list)
            }
        }
        "keyframes" => p.parse_nested_block(rule_list),
        "font-face"
        | "page"
        | "property"
        | "counter-style"
        | "font-palette-values"
        | "view-transition"
        | "position-try" => p.parse_nested_block(declaration_list),
        _ => p.parse_nested_block(nested),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(css: &str) -> Result<(), String> {
        check(css, CssKind::Sheet).map_err(|e| e.to_string())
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
            Ok(())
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
