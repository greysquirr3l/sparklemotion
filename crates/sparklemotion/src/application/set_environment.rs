//! Supply what the cascade cannot discover by itself: element states and theme values.

use crate::domain::element_state::ElementState;
use crate::domain::ids::NodeId;

/// The engine side of caller-supplied state. [`move_hover`] and [`apply_theme`] drive it.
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
///
/// ```
/// use sparklemotion::application::set_environment::{EnvironmentSink, move_hover};
/// use sparklemotion::domain::element_state::ElementState;
/// use sparklemotion::domain::ids::NodeId;
///
/// #[derive(Default)]
/// struct Sink(Vec<(u64, bool)>);
/// impl EnvironmentSink for Sink {
///     type Error = ();
///     fn set_state(&mut self, node: NodeId, _: ElementState, on: bool) -> Result<(), ()> {
///         self.0.push((node.0, on));
///         Ok(())
///     }
///     fn set_custom_property(&mut self, _: NodeId, _: &str, _: &str) -> Result<(), ()> {
///         Ok(())
///     }
/// }
///
/// let mut sink = Sink::default();
/// move_hover(&mut sink, Some(NodeId(1)), Some(NodeId(2))).expect("moves");
/// assert_eq!(sink.0, [(1, false), (2, true)]);
/// ```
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
///
/// ```
/// use sparklemotion::application::set_environment::{EnvironmentSink, apply_theme};
/// use sparklemotion::domain::element_state::ElementState;
/// use sparklemotion::domain::ids::NodeId;
///
/// #[derive(Default)]
/// struct Sink(Vec<String>);
/// impl EnvironmentSink for Sink {
///     type Error = ();
///     fn set_state(&mut self, _: NodeId, _: ElementState, _: bool) -> Result<(), ()> {
///         Ok(())
///     }
///     fn set_custom_property(&mut self, node: NodeId, name: &str, value: &str) -> Result<(), ()> {
///         self.0.push(format!("{} {name}: {value}", node.0));
///         Ok(())
///     }
/// }
///
/// let mut sink = Sink::default();
/// apply_theme(&mut sink, NodeId(1), &[("--accent", "red")]).expect("themes");
/// assert_eq!(sink.0, ["1 --accent: red"]);
/// ```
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

/// Moves a pointer state (hover, active) from one chain of elements to another.
///
/// Elements only in `from` lose it and elements only in `to` gain it; elements in both are not touched. A
/// chain is an element and its ancestors, because `:hover` and `:active` match the ancestors of
/// the element under the pointer too.
///
/// # Errors
///
/// Returns the first error from the sink; earlier changes stay applied.
///
/// ```
/// use sparklemotion::application::set_environment::{EnvironmentSink, move_pointer_state};
/// use sparklemotion::domain::element_state::ElementState;
/// use sparklemotion::domain::ids::NodeId;
///
/// #[derive(Default)]
/// struct Sink(Vec<(u64, bool)>);
/// impl EnvironmentSink for Sink {
///     type Error = ();
///     fn set_state(&mut self, node: NodeId, _: ElementState, on: bool) -> Result<(), ()> {
///         self.0.push((node.0, on));
///         Ok(())
///     }
///     fn set_custom_property(&mut self, _: NodeId, _: &str, _: &str) -> Result<(), ()> {
///         Ok(())
///     }
/// }
///
/// let mut sink = Sink::default();
/// let (a, b, root) = (NodeId(3), NodeId(4), NodeId(1));
/// move_pointer_state(&mut sink, ElementState::Hover, &[a, root], &[b, root]).expect("moves");
/// assert_eq!(sink.0, [(3, false), (4, true)]);
/// ```
pub fn move_pointer_state<S: EnvironmentSink>(
    sink: &mut S,
    state: ElementState,
    from: &[NodeId],
    to: &[NodeId],
) -> Result<(), S::Error> {
    for node in from.iter().filter(|n| !to.contains(n)) {
        sink.set_state(*node, state, false)?;
    }
    for node in to.iter().filter(|n| !from.contains(n)) {
        sink.set_state(*node, state, true)?;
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
    fn pointer_state_moves_between_chains() {
        let mut f = Fake::default();
        let (a, b, root) = (NodeId(3), NodeId(4), NodeId(1));
        move_pointer_state(&mut f, ElementState::Active, &[a, root], &[b, root]).expect("moves");
        assert_eq!(f.0, ["3 Active false", "4 Active true"]);
    }

    #[test]
    fn theme_stops_at_a_bad_name() {
        let mut f = Fake::default();
        let r = apply_theme(&mut f, NodeId(9), &[("--a", "1"), ("b", "2"), ("--c", "3")]);
        assert_eq!(r, Err("bad b".to_owned()));
        assert_eq!(f.0, ["9 --a=1"]);
    }
}
