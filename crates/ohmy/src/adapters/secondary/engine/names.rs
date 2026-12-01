//! Validation of names that reach the engine as text. Each check runs once, where the name
//! enters; the rest of the adapter works with the accepted form.

use super::error::{EngineError, NameKind};

fn reject(kind: NameKind, name: &str) -> EngineError {
    EngineError::InvalidName {
        kind,
        name: name.to_owned(),
    }
}

/// An HTML element name: a lower-case letter, then letters, digits, or `-`.
pub(super) fn tag(name: &str) -> Result<String, EngineError> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(name.to_owned())
    } else {
        Err(reject(NameKind::Tag, name))
    }
}

/// An attribute name, folded to lower case as HTML does.
pub(super) fn attribute(name: &str) -> Result<String, EngineError> {
    let mut chars = name.chars();
    let ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == ':')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'));
    if ok {
        Ok(name.to_ascii_lowercase())
    } else {
        Err(reject(NameKind::Attribute, name))
    }
}

/// One class token: non-empty and free of white space.
pub(super) fn class(token: &str) -> Result<&str, EngineError> {
    if token.is_empty() || token.chars().any(|c| c.is_ascii_whitespace()) {
        Err(reject(NameKind::Class, token))
    } else {
        Ok(token)
    }
}

/// A CSS property name, including `--custom` ones: letters, digits, `-`, `_`.
pub(super) fn property(name: &str) -> Result<&str, EngineError> {
    let ok = !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(name)
    } else {
        Err(reject(NameKind::Property, name))
    }
}

/// A custom property name: `--` and at least one more name character.
pub(super) fn custom_property(name: &str) -> Result<&str, EngineError> {
    match name.strip_prefix("--") {
        Some(rest) if !rest.is_empty() && property(name).is_ok() => Ok(name),
        _ => Err(reject(NameKind::CustomProperty, name)),
    }
}

/// `userName` becomes `user-name`, so a script-style dataset key finds its `data-*` attribute.
pub(super) fn kebab(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 2);
    for c in key.chars() {
        if c.is_ascii_uppercase() {
            out.push('-');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_checked_by_kind() {
        assert!(tag("div").is_ok() && tag("my-element").is_ok());
        assert!(tag("Div").is_err() && tag("").is_err() && tag("a b").is_err());
        assert_eq!(attribute("Data-Id").ok().as_deref(), Some("data-id"));
        assert!(attribute("1a").is_err() && attribute("a b").is_err());
        assert!(class("on").is_ok() && class("a b").is_err() && class("").is_err());
        assert!(property("margin-top").is_ok() && property("--x").is_ok());
        assert!(property("a;b").is_err() && property("").is_err());
        assert!(custom_property("--brand").is_ok());
        assert!(custom_property("--").is_err() && custom_property("brand").is_err());
    }

    #[test]
    fn dataset_keys_convert_to_attribute_names() {
        assert_eq!(kebab("userName"), "user-name");
        assert_eq!(kebab("id"), "id");
    }
}
