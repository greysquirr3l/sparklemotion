//! The CSS support matrix. Each row probes one feature against the real engine and records
//! what it observed; `docs/css-support-matrix.md` must equal what the rows render, so the
//! document cannot drift from the engine.
//!
//! Statuses come from evidence, not from a table someone typed:
//!
//! - `unsupported`: the parser dropped the declaration, rule, or selector.
//! - `parsed-but-ignored`: it parsed, but the behaviour it asks for did not happen.
//! - `supported`: it parsed and the behaviour was observed (a box size, a transform, a
//!   computed value reaching the style).
//! - `unknown`: the engine's public API cannot answer, and the row says why.
//!
//! Run `OHMY_BLESS=1 cargo test -p ohmy --features document engine::tests::matrix` to rewrite
//! the generated part of the document after an intended change.

#![expect(
    clippy::float_cmp,
    clippy::too_many_lines,
    unreachable_pub,
    reason = "layout values here are whole CSS pixels, each row list is data, and the probe items are shared by sibling files"
)]

mod probe;
mod rows_rules;
mod rows_selectors;
mod rows_values;

use probe::Row;

/// Whether the behaviour a parsed feature asks for was observed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// Observed.
    Yes,
    /// Looked for and absent.
    No,
    /// The public API cannot show it; the text says why.
    Cannot(&'static str),
}

/// What a probe saw.
#[derive(Debug, Clone, Copy)]
pub struct Observation {
    /// The engine kept the declaration, rule, or selector.
    pub parsed: bool,
    /// The behaviour followed.
    pub effect: Effect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Supported,
    ParsedIgnored,
    Unsupported,
    Unknown(&'static str),
}

impl Status {
    fn of(obs: Observation) -> Self {
        match (obs.parsed, obs.effect) {
            (false, _) => Self::Unsupported,
            (true, Effect::Yes) => Self::Supported,
            (true, Effect::No) => Self::ParsedIgnored,
            (true, Effect::Cannot(why)) => Self::Unknown(why),
        }
    }

    fn text(self) -> String {
        match self {
            Self::Supported => "supported".into(),
            Self::ParsedIgnored => "parsed-but-ignored".into(),
            Self::Unsupported => "unsupported".into(),
            Self::Unknown(why) => format!("unknown ({why})"),
        }
    }
}

fn all_rows() -> Vec<Row> {
    let mut rows = rows_selectors::rows();
    rows.extend(rows_values::rows());
    rows.extend(rows_rules::rows());
    rows
}

/// How the engine answers `@supports` for a row, and whether that answer is honest.
fn supports_columns(row: &Row, status: Status) -> (String, String, bool) {
    if row.supports.is_empty() {
        return ("-".into(), "n/a".into(), false);
    }
    let doc = probe::bare();
    let says = doc.supports(row.supports);
    let (verdict, defect) = match (status, says) {
        (Status::Supported, true) | (Status::Unsupported | Status::ParsedIgnored, false) => {
            ("honest", false)
        }
        (Status::Supported, false) => ("conservative", false),
        (Status::Unknown(_), _) => ("unverified", false),
        (Status::ParsedIgnored | Status::Unsupported, true) => ("DEFECT: claims support", true),
    };
    (
        format!("`{}`", row.supports),
        format!("{says}; {verdict}"),
        defect,
    )
}

fn render() -> String {
    use std::fmt::Write as _;
    let mut table = String::from(
        "| Feature | Status | `@supports` probe | `@supports` answer | Gap owner | Evidence |\n\
         |---|---|---|---|---|---|\n",
    );
    let mut counts = [0_usize; 4];
    let mut defects = Vec::new();
    for row in all_rows() {
        let status = Status::of((row.check)());
        counts[match status {
            Status::Supported => 0,
            Status::ParsedIgnored => 1,
            Status::Unsupported => 2,
            Status::Unknown(_) => 3,
        }] += 1;
        let (probe, answer, defect) = supports_columns(&row, status);
        if defect {
            defects.push(format!(
                "- {} is {} but `@supports {}` is true. Fix: {}.",
                row.feature,
                status.text(),
                row.supports,
                row.owner
            ));
        }
        let owner = if status == Status::Supported {
            "-"
        } else {
            row.owner
        };
        writeln!(
            table,
            "| {} | {} | {probe} | {answer} | {owner} | {} |",
            row.feature,
            status.text(),
            row.evidence
        )
        .expect("writing to a String");
    }
    let [supported, ignored, unsupported, unknown] = counts;
    let mut out = format!(
        "Totals: {supported} supported, {ignored} parsed-but-ignored, {unsupported} \
         unsupported, {unknown} unknown.\n\n{table}\n### `@supports` defects\n\n"
    );
    if defects.is_empty() {
        out.push_str("None.\n");
    } else {
        for d in defects {
            out.push_str(&d);
            out.push('\n');
        }
    }
    out
}

const START: &str = "<!-- matrix:start -->";
const END: &str = "<!-- matrix:end -->";

fn doc_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/css-support-matrix.md")
}

/// Splits a table line on `|` that is not escaped, trimming every cell.
fn split_cells(line: &str) -> Vec<String> {
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in line.trim().chars() {
        match (escaped, c) {
            (false, '|') => cells.push(String::new()),
            (false, '\\') => {
                escaped = true;
                if let Some(last) = cells.last_mut() {
                    last.push(c);
                }
            }
            _ => {
                escaped = false;
                if let Some(last) = cells.last_mut() {
                    last.push(c);
                }
            }
        }
    }
    cells.iter().map(|c| c.trim().to_owned()).collect()
}

fn is_separator(cells: &[String]) -> bool {
    let inner: Vec<_> = cells.iter().filter(|c| !c.is_empty()).collect();
    !inner.is_empty()
        && inner
            .iter()
            .all(|c| c.contains('-') && c.chars().all(|ch| matches!(ch, '-' | ':')))
}

/// The matrix region as data: blank lines and separator rows are dropped and every table
/// cell is trimmed, so an editor that re-pads the table does not change the result while a
/// changed status, answer, owner or evidence does.
fn parse_region(region: &str) -> Vec<Vec<String>> {
    region
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .filter_map(|l| {
            if l.starts_with('|') {
                let cells = split_cells(l);
                (!is_separator(&cells)).then_some(cells)
            } else {
                Some(vec![l.to_owned()])
            }
        })
        .collect()
}

fn region_of(text: &str) -> &str {
    let (_, rest) = text.split_once(START).expect("start marker");
    rest.split_once(END).expect("end marker").0
}

fn bless_requested() -> bool {
    std::env::var("OHMY_BLESS").is_ok_and(|v| v == "1")
}

#[test]
fn the_matrix_document_equals_what_the_engine_shows() {
    let path = doc_path();
    let text = std::fs::read_to_string(&path).expect("docs/css-support-matrix.md exists");
    let fresh_region = render();
    if bless_requested() {
        let (head, rest) = text.split_once(START).expect("start marker");
        let (_, tail) = rest.split_once(END).expect("end marker");
        let fresh = format!("{head}{START}\n{fresh_region}{END}{tail}");
        std::fs::write(&path, fresh).expect("writes");
        return;
    }
    assert!(
        parse_region(region_of(&text)) == parse_region(&fresh_region),
        "docs/css-support-matrix.md is stale; run with OHMY_BLESS=1 and review the diff"
    );
}

#[test]
fn the_comparison_ignores_table_padding_and_blank_lines() {
    let canonical = "Totals: 1 supported.\n\n| A | B |\n|---|---|\n| x | y \\| z |\n";
    let padded = "\nTotals: 1 supported.\n\n| A   | B         |\n| --- | :-------- |\n\n| x   | y \\| z    |\n\n";
    assert_eq!(parse_region(canonical), parse_region(padded));
    assert_eq!(parse_region(canonical).len(), 3);
}

#[test]
fn the_comparison_fails_when_a_cell_or_the_totals_change() {
    let canonical = "Totals: 1 supported.\n\n| A | B |\n|---|---|\n| x | y |\n";
    let changed_cell = "Totals: 1 supported.\n\n| A | B |\n|---|---|\n| x | z |\n";
    let changed_totals = "Totals: 2 supported.\n\n| A | B |\n|---|---|\n| x | y |\n";
    let extra_column = "Totals: 1 supported.\n\n| A | B |\n|---|---|\n| x | y | w |\n";
    assert_ne!(parse_region(canonical), parse_region(changed_cell));
    assert_ne!(parse_region(canonical), parse_region(changed_totals));
    assert_ne!(parse_region(canonical), parse_region(extra_column));
}

#[test]
fn every_row_that_is_not_supported_names_the_task_that_owns_the_gap() {
    for row in all_rows() {
        let status = Status::of((row.check)());
        if status != Status::Supported {
            assert!(
                row.owner.starts_with('T'),
                "{} is {} but names no owner task",
                row.feature,
                status.text()
            );
        }
    }
}

#[test]
fn every_feature_of_the_task_list_has_a_row() {
    let features: Vec<_> = all_rows().into_iter().map(|r| r.feature).collect();
    let all = features.join("\n");
    for needle in [
        ":has()",
        ":focus-within",
        ":focus-visible",
        ":placeholder-shown",
        ":user-invalid",
        ":user-valid",
        ":popover-open",
        "`translate`",
        "`scale`",
        "`rotate`",
        "`inset`",
        "color-mix",
        "rgb(r g b / a)",
        "CSS nesting",
        "nested `@starting-style`",
        "`@supports`",
        "prefers-reduced-motion",
        "`dvh`",
        "`lh`",
        "position: sticky",
        "scroll-padding-top",
        "caret-color",
        "accent-color",
        "field-sizing",
        "scroll-timeline-name",
        "animation-timeline",
        "animation-range",
        "anchor-name",
        "position-anchor",
        "`anchor()`",
        "`anchor-size()`",
        "transition-behavior",
        "`overlay` transition",
        "`display` transition",
        "oklch()",
        "oklab()",
        "@property",
        "view()",
        "named ranges",
        "timeline-scope",
        "sibling-index()",
        "sibling-count()",
        "clip-path",
        "preserve-3d",
        "text-shadow",
        "backdrop-filter",
        "`filter`",
        "counters",
        "@container",
        "aspect-ratio",
        "text-wrap",
        "::before",
        "attr()",
        "clamp()",
        "<video>",
    ] {
        assert!(all.contains(needle), "no matrix row mentions {needle}");
    }
}
