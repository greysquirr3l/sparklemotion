//! Resolving a length the engine did not compute.
//!
//! The CSS shim moves `scroll-padding` to a custom property, which keeps the value as it was
//! written, so a percentage, a `rem` or a `calc()` reaches us unresolved. This module reads
//! them the way a browser does: a percentage is a share of the scrollport, an `em` a share of
//! the element's font size, a `rem` a share of the root element's, and a `calc()` the
//! arithmetic it spells out. The comparison functions `min()`, `max()` and `clamp()` are
//! read as well, and they take calculations of their own.
//!
//! The units that need a measure the engine does not have are not read: a font metric
//! (`ex`, `ch`, `lh`) needs the font's own measures, and a container unit (`cqw`) needs the
//! size of the container it is read in.

use cssparser::{BasicParseErrorKind, ParseError, Parser, Token};

use crate::domain::geometry::Size;

/// The font size a document has before any rule says otherwise.
pub(crate) const DEFAULT_FONT_SIZE: f32 = 16.0;

/// The bases a length is resolved against.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Bases {
    /// The scrollport: a percentage is a share of it, on the axis the length is on.
    pub(crate) scrollport: Size,
    /// The viewport: a `vw` is a share of its width, and a `vh` a share of its height.
    pub(crate) viewport: Size,
    /// The font size of the element the length is on: an `em` is a share of it.
    pub(crate) font_size: f32,
    /// The font size of the root element: a `rem` is a share of it.
    pub(crate) root_font_size: f32,
}

impl Bases {
    /// The base a percentage is a share of, on an axis.
    const fn percent(&self, horizontal: bool) -> f32 {
        if horizontal {
            self.scrollport.width.0
        } else {
            self.scrollport.height.0
        }
    }

    /// The smaller of the viewport's dimensions, which a `vmin` is a share of.
    const fn viewport_min(&self) -> f32 {
        self.viewport.width.0.min(self.viewport.height.0)
    }

    /// The larger of the viewport's dimensions, which a `vmax` is a share of.
    const fn viewport_max(&self) -> f32 {
        self.viewport.width.0.max(self.viewport.height.0)
    }
}

/// A value in a length, as it was written.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    /// A number, which only multiplies and divides.
    Number(f32),
    /// A length in pixels.
    Px(f32),
    /// A share of the base, as a percentage.
    Percent(f32),
    /// A number of `em`s, of the element's font size.
    Em(f32),
    /// A number of `rem`s, of the root element's font size.
    Rem(f32),
    /// A number of `vw`s, of the viewport's width.
    Vw(f32),
    /// A number of `vh`s, of the viewport's height.
    Vh(f32),
    /// A number of `vmin`s, of the smaller viewport dimension.
    Vmin(f32),
    /// A number of `vmax`s, of the larger viewport dimension.
    Vmax(f32),
    /// A sum or a product of two values.
    Binary {
        /// The value on the left of the operator.
        left: Box<Self>,
        /// The operator between them.
        operator: Operator,
        /// The value on the right of the operator.
        right: Box<Self>,
    },
    /// The smallest of its arguments.
    Minimum(Vec<Self>),
    /// The largest of its arguments.
    Maximum(Vec<Self>),
    /// The value between its bounds.
    Clamp {
        /// The lower bound.
        min: Box<Self>,
        /// The value between the bounds.
        value: Box<Self>,
        /// The upper bound.
        max: Box<Self>,
    },
}

/// The operator between two values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Operator {
    /// Addition.
    Add,
    /// Subtraction.
    Subtract,
    /// Multiplication.
    Multiply,
    /// Division.
    Divide,
}

/// What one component of a value is.
enum Kind {
    /// A value that is complete.
    Value(Value),
    /// A calculation, whose block the parser still has to read.
    Calculation(Math),
}

/// The calculation a function holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Math {
    /// `calc()`, a sum.
    Sum,
    /// `min()`, the smallest of its arguments.
    Minimum,
    /// `max()`, the largest of its arguments.
    Maximum,
    /// `clamp()`, the value between its bounds.
    Clamp,
}

/// The values a declaration holds, one per component, as they were written.
///
/// `None` when the text holds anything that is not a length, which is what a browser does
/// with a declaration it cannot parse.
pub(crate) fn components(text: &str) -> Option<Vec<Value>> {
    let mut parser = Parser::new(text);
    let mut parts = Vec::new();
    loop {
        let kind = match parser.next() {
            Ok(token) => kind(token)?,
            Err(error) if matches!(error.kind, BasicParseErrorKind::EndOfInput) => break,
            Err(_) => return None,
        };
        match kind {
            Kind::Value(value) => parts.push(value),
            Kind::Calculation(math) => parts.push(calculation(&mut parser, math)?),
        }
    }
    Some(parts)
}

/// The pixels a value holds, or `None` when it is not a length.
///
/// `horizontal` says which axis the value is on: a percentage is a share of the scrollport's
/// width on the horizontal one, and of its height on the vertical one.
pub(crate) fn resolve(value: &Value, bases: &Bases, horizontal: bool) -> Option<f32> {
    let pixels = as_length(value, bases, horizontal)?;
    // The property takes a length of zero or more, so a length below zero is invalid.
    (pixels.is_finite() && pixels >= 0.0).then_some(pixels)
}

/// The pixels a value holds, when it is a length and not a number.
fn as_length(value: &Value, bases: &Bases, horizontal: bool) -> Option<f32> {
    match quantity(value, bases, horizontal)? {
        Quantity::Length(pixels) => Some(pixels),
        Quantity::Number(_) => None,
    }
}

/// The pixels a plain length holds, or `None` when the value is not one.
pub(crate) fn px(text: &str) -> Option<f32> {
    let number = text.trim().strip_suffix("px")?.trim();
    let value = number.parse::<f32>().ok()?;
    value.is_finite().then_some(value)
}

/// What the parser is at, or `None` when it is at nothing a length can be.
fn kind(token: &Token<'_>) -> Option<Kind> {
    match token {
        Token::Number {
            value,
            has_sign: _,
            int_value: _,
        } => Some(Kind::Value(Value::Number(*value))),
        Token::Percentage {
            unit_value,
            has_sign: _,
            int_value: _,
        } => Some(Kind::Value(Value::Percent(*unit_value))),
        Token::Dimension {
            value,
            unit,
            has_sign: _,
            int_value: _,
        } => dimension(*value, unit).map(Kind::Value),
        Token::Function(name) => math(name).map(Kind::Calculation),
        Token::ParenthesisBlock => Some(Kind::Calculation(Math::Sum)),
        _ => None,
    }
}

/// The calculation a function calls for, or `None` for a function this does not read.
fn math(name: &str) -> Option<Math> {
    match name.to_ascii_lowercase().as_str() {
        "calc" => Some(Math::Sum),
        "min" => Some(Math::Minimum),
        "max" => Some(Math::Maximum),
        "clamp" => Some(Math::Clamp),
        _ => None,
    }
}

/// The value a dimension holds, or `None` for a unit this does not read.
fn dimension(value: f32, unit: &str) -> Option<Value> {
    let value = match unit.to_ascii_lowercase().as_str() {
        "px" => Value::Px(value),
        "em" => Value::Em(value),
        "rem" => Value::Rem(value),
        "vw" => Value::Vw(value),
        "vh" => Value::Vh(value),
        "vmin" => Value::Vmin(value),
        "vmax" => Value::Vmax(value),
        // The absolute units, at the ninety-six CSS pixels to the inch of the reference pixel.
        "in" => Value::Px(value * 96.0),
        "cm" => Value::Px(value * 96.0 / 2.54),
        "mm" => Value::Px(value * 96.0 / 25.4),
        "q" => Value::Px(value * 96.0 / 101.6),
        "pt" => Value::Px(value * 96.0 / 72.0),
        "pc" => Value::Px(value * 96.0 / 6.0),
        _ => return None,
    };
    Some(value)
}

/// The calculation a function holds.
fn calculation(parser: &mut Parser<'_>, math: Math) -> Option<Value> {
    match math {
        Math::Sum => parser
            .parse_nested_block(|inner| {
                let (value, end) = sum(inner).ok_or_else(ParseError::<()>::unexpected_token)?;
                match end {
                    End::Done => Ok(value),
                    _ => Err(ParseError::unexpected_token()),
                }
            })
            .ok(),
        Math::Minimum | Math::Maximum => {
            let arguments = arguments(parser)?;
            if arguments.is_empty() {
                // A comparison needs an argument to compare.
                return None;
            }
            Some(if math == Math::Minimum {
                Value::Minimum(arguments)
            } else {
                Value::Maximum(arguments)
            })
        }
        Math::Clamp => {
            let arguments = arguments(parser)?;
            if arguments.len() != 3 {
                return None;
            }
            let mut arguments = arguments.into_iter();
            Some(Value::Clamp {
                min: Box::new(arguments.next()?),
                value: Box::new(arguments.next()?),
                max: Box::new(arguments.next()?),
            })
        }
    }
}

/// The calculations a comparison function holds, one per argument.
fn arguments(parser: &mut Parser<'_>) -> Option<Vec<Value>> {
    parser
        .parse_nested_block(|inner| {
            let mut arguments = Vec::new();
            loop {
                let (value, end) = sum(inner).ok_or_else(ParseError::<()>::unexpected_token)?;
                arguments.push(value);
                match end {
                    End::Done => return Ok(arguments),
                    End::Comma => {}
                    _ => return Err(ParseError::unexpected_token()),
                }
            }
        })
        .ok()
}

/// What a calculation ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// An operator that joins this value to the next one.
    Operator(Operator),
    /// The end of the calculation.
    Done,
    /// A comma, which ends one argument of a comparison.
    Comma,
    /// A token that is not part of a calculation, which makes it invalid.
    Unexpected,
}

/// A sum: products joined by `+` or `-`, and what ended it.
fn sum(parser: &mut Parser<'_>) -> Option<(Value, End)> {
    let (mut left, mut end) = product(parser)?;
    loop {
        let End::Operator(operator) = end else {
            return Some((left, end));
        };
        let (right, next) = product(parser)?;
        left = Value::Binary {
            left: Box::new(left),
            operator,
            right: Box::new(right),
        };
        end = next;
    }
}

/// A product: values joined by `*` or `/`.
///
/// A `+` or a `-` ends the product and is handed back, because a sum is what joins them.
fn product(parser: &mut Parser<'_>) -> Option<(Value, End)> {
    let mut left = operand(parser)?;
    loop {
        let end = match parser.next() {
            Ok(Token::Delim('*')) => End::Operator(Operator::Multiply),
            Ok(Token::Delim('/')) => End::Operator(Operator::Divide),
            Ok(Token::Delim('+')) => End::Operator(Operator::Add),
            Ok(Token::Delim('-')) => End::Operator(Operator::Subtract),
            Ok(Token::Comma) => End::Comma,
            Ok(_) => End::Unexpected,
            Err(_) => End::Done,
        };
        let End::Operator(operator) = end else {
            return Some((left, end));
        };
        let right = operand(parser)?;
        left = Value::Binary {
            left: Box::new(left),
            operator,
            right: Box::new(right),
        };
    }
}

/// A value in a calculation: a number, a length, a percentage, or a parenthesised sum.
fn operand(parser: &mut Parser<'_>) -> Option<Value> {
    match kind(parser.next().ok()?)? {
        Kind::Value(value) => Some(value),
        Kind::Calculation(math) => calculation(parser, math),
    }
}

/// A number or a length, as a calculation holds it.
enum Quantity {
    /// A number, which is not a length.
    Number(f32),
    /// A length in pixels.
    Length(f32),
}

/// The quantity a value holds, once it is resolved against the bases.
fn quantity(value: &Value, bases: &Bases, horizontal: bool) -> Option<Quantity> {
    match value {
        Value::Number(number) => Some(Quantity::Number(*number)),
        Value::Px(pixels) => Some(Quantity::Length(*pixels)),
        Value::Percent(share) => Some(Quantity::Length(share * bases.percent(horizontal))),
        Value::Em(number) => Some(Quantity::Length(number * bases.font_size)),
        Value::Rem(number) => Some(Quantity::Length(number * bases.root_font_size)),
        Value::Vw(number) => Some(Quantity::Length(number * bases.viewport.width.0 / 100.0)),
        Value::Vh(number) => Some(Quantity::Length(number * bases.viewport.height.0 / 100.0)),
        Value::Vmin(number) => Some(Quantity::Length(number * bases.viewport_min() / 100.0)),
        Value::Vmax(number) => Some(Quantity::Length(number * bases.viewport_max() / 100.0)),
        Value::Binary {
            left,
            operator,
            right,
        } => {
            let left = quantity(left, bases, horizontal)?;
            let right = quantity(right, bases, horizontal)?;
            combine(*operator, left, right)
        }
        Value::Minimum(values) => {
            let mut smallest: Option<f32> = None;
            for value in values {
                let pixels = as_length(value, bases, horizontal)?;
                smallest = Some(smallest.map_or(pixels, |current| current.min(pixels)));
            }
            Some(Quantity::Length(smallest?))
        }
        Value::Maximum(values) => {
            let mut largest: Option<f32> = None;
            for value in values {
                let pixels = as_length(value, bases, horizontal)?;
                largest = Some(largest.map_or(pixels, |current| current.max(pixels)));
            }
            Some(Quantity::Length(largest?))
        }
        Value::Clamp { min, value, max } => {
            let min = as_length(min, bases, horizontal)?;
            let value = as_length(value, bases, horizontal)?;
            let max = as_length(max, bases, horizontal)?;
            // The minimum wins when the two bounds are in the wrong order.
            Some(Quantity::Length(min.max(value.min(max))))
        }
    }
}

/// The quantity two quantities make, or `None` when their types do not go together.
fn combine(operator: Operator, left: Quantity, right: Quantity) -> Option<Quantity> {
    match (operator, left, right) {
        (Operator::Add, Quantity::Number(a), Quantity::Number(b)) => Some(Quantity::Number(a + b)),
        (Operator::Add, Quantity::Length(a), Quantity::Length(b)) => Some(Quantity::Length(a + b)),
        (Operator::Subtract, Quantity::Number(a), Quantity::Number(b)) => {
            Some(Quantity::Number(a - b))
        }
        (Operator::Subtract, Quantity::Length(a), Quantity::Length(b)) => {
            Some(Quantity::Length(a - b))
        }
        (Operator::Multiply, Quantity::Number(a), Quantity::Number(b)) => {
            Some(Quantity::Number(a * b))
        }
        (Operator::Multiply, Quantity::Number(a), Quantity::Length(b))
        | (Operator::Multiply, Quantity::Length(a), Quantity::Number(b)) => {
            Some(Quantity::Length(a * b))
        }
        (Operator::Divide, Quantity::Number(a), Quantity::Number(b)) => {
            finite(a / b).map(Quantity::Number)
        }
        (Operator::Divide, Quantity::Length(a), Quantity::Number(b)) => {
            finite(a / b).map(Quantity::Length)
        }
        _ => None,
    }
}

/// The number, when it is one a length can carry.
fn finite(number: f32) -> Option<f32> {
    number.is_finite().then_some(number)
}
