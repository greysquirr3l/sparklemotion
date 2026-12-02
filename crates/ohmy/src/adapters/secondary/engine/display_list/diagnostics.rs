//! What the builder could not paint, reported once per kind.

use crate::domain::build_report::BuildDiagnostic;
pub(super) use crate::domain::build_report::DiagnosticKind;
use crate::domain::ids::NodeId;

/// Collects diagnostics, one entry per kind.
#[derive(Debug, Default)]
pub(super) struct Diagnostics(Vec<BuildDiagnostic>);

impl Diagnostics {
    pub(super) fn note(&mut self, kind: DiagnosticKind, node: NodeId) {
        if let Some(entry) = self.0.iter_mut().find(|d| d.kind == kind) {
            entry.count = entry.count.saturating_add(1);
        } else {
            self.0.push(BuildDiagnostic {
                kind,
                first_node: node,
                count: 1,
            });
        }
    }

    pub(super) fn into_vec(self) -> Vec<BuildDiagnostic> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_is_reported_once_with_a_count() {
        let mut d = Diagnostics::default();
        d.note(DiagnosticKind::BorderImageSkipped, NodeId(4));
        d.note(DiagnosticKind::BorderImageSkipped, NodeId(9));
        d.note(DiagnosticKind::TileLimit, NodeId(1));
        let all = d.into_vec();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].first_node, NodeId(4));
        assert_eq!(all[0].count, 2);
    }
}
