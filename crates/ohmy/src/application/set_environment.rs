//! Supply what the cascade cannot discover by itself: element states and theme values.

use crate::domain::element_state::ElementState;
use crate::domain::ids::NodeId;

/// The engine side of caller-supplied state.
pub trait EnvironmentSink {
    /// The adapter's typed failure.
    type Error;

    /// Turns an element state on or off.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a missing node or a state the element cannot have.
    fn set_state(&mut self, node: NodeId, state: ElementState, on: bool)
    -> Result<(), Self::Error>;

    /// Sets a `--custom-property` on an element.
    ///
    /// # Errors
    ///
    /// Returns the adapter's error for a bad name, value, or node.
    fn set_custom_property(
        &mut self,
        node: NodeId,
        name: &str,
        value: &str,
    ) -> Result<(), Self::Error>;
}

/// Moves the pointer state from one element to another: the old one stops being hovered, the
/// new one starts. Either may be absent.
///
/// # Errors
///
/// Returns the first error from the sink.
pub fn move_hover<S: EnvironmentSink>(
    sink: &mut S,
    from: Option<NodeId>,
    to: Option<NodeId>,
) -> Result<(), S::Error> {
    if from == to {
        return Ok(());
    }
    if let Some(old) = from {
        sink.set_state(old, ElementState::Hover, false)?;
    }
    if let Some(new) = to {
        sink.set_state(new, ElementState::Hover, true)?;
    }
    Ok(())
}

/// Applies a theme: each `(name, value)` pair becomes a custom property on `root`.
///
/// # Errors
///
/// Returns the first error from the sink; earlier pairs stay applied.
pub fn apply_theme<S: EnvironmentSink>(
    sink: &mut S,
    root: NodeId,
    theme: &[(&str, &str)],
) -> Result<(), S::Error> {
    for (name, value) in theme {
        sink.set_custom_property(root, name, value)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake(Vec<String>);
    impl EnvironmentSink for Fake {
        type Error = String;
        fn set_state(&mut self, n: NodeId, s: ElementState, on: bool) -> Result<(), String> {
            self.0.push(format!("{} {:?} {on}", n.0, s));
            Ok(())
        }
        fn set_custom_property(&mut self, n: NodeId, name: &str, v: &str) -> Result<(), String> {
            if name.starts_with("--") {
                self.0.push(format!("{} {name}={v}", n.0));
                Ok(())
            } else {
                Err(format!("bad {name}"))
            }
        }
    }

    #[test]
    fn hover_moves_and_ignores_no_change() {
        let mut f = Fake::default();
        assert_eq!(move_hover(&mut f, Some(NodeId(1)), Some(NodeId(2))), Ok(()));
        assert_eq!(f.0, ["1 Hover false", "2 Hover true"]);
        assert_eq!(move_hover(&mut f, Some(NodeId(2)), Some(NodeId(2))), Ok(()));
        assert_eq!(f.0.len(), 2);
    }

    #[test]
    fn theme_stops_at_a_bad_name() {
        let mut f = Fake::default();
        let r = apply_theme(&mut f, NodeId(9), &[("--a", "1"), ("b", "2"), ("--c", "3")]);
        assert_eq!(r, Err("bad b".to_owned()));
        assert_eq!(f.0, ["9 --a=1"]);
    }
}
