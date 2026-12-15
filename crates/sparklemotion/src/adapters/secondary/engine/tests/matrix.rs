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
//! Run `SPARKLEMOTION_BLESS=1 cargo test -p sparklemotion --features document engine::tests::matrix` to rewrite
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
mod rows_timelines;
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

/// How `@supports` is answered for a row, and whether that answer is honest. `raw` asks the
/// engine alone; otherwise the answer goes through the CSS shim.
fn supports_answer(row: &Row, status: Status, raw: bool) -> (String, bool) {
    if row.supports.is_empty() {
        return ("n/a".into(), false);
    }
    let says = probe::in_mode(raw, || probe::bare().supports(row.supports));
    let (verdict, defect) = match (status, says) {
        (Status::Supported, true) | (Status::Unsupported | Status::ParsedIgnored, false) => {
            ("honest", false)
        }
        (Status::Supported, false) => ("conservative", false),
        (Status::Unknown(_), _) => ("unverified", false),
        (Status::ParsedIgnored | Status::Unsupported, true) => ("DEFECT: claims support", true),
    };
    (format!("{says}; {verdict}"), defect)
}

/// The status of a row against the engine alone (`raw`) or through the shim.
fn status_of(row: &Row, raw: bool) -> Status {
    probe::in_mode(raw, || Status::of((row.check)()))
}

const fn bucket(status: Status) -> usize {
    match status {
        Status::Supported => 0,
        Status::ParsedIgnored => 1,
        Status::Unsupported => 2,
        Status::Unknown(_) => 3,
    }
}

fn totals(counts: [usize; 4]) -> String {
    let [supported, ignored, unsupported, unknown] = counts;
    format!(
        "{supported} supported, {ignored} parsed-but-ignored, {unsupported} unsupported, \
         {unknown} unknown"
    )
}

fn defect_list(defects: &[String]) -> String {
    if defects.is_empty() {
        return "None.\n".into();
    }
    let mut out = String::new();
    for d in defects {
        out.push_str(d);
        out.push('\n');
    }
    out
}

fn render() -> String {
    use std::fmt::Write as _;
    // The separator row is padded like the rest of the documentation's tables, so a
    // blessed document does not undo the style the other documents use.
    let mut table = String::from(
        "| Feature | Engine | With the shim | `@supports` probe | Engine answer | \
         Answer with the shim | Gap owner | Evidence |\n\
         | --- | --- | --- | --- | --- | --- | --- | --- |\n",
    );
    let mut raw_counts = [0_usize; 4];
    let mut counts = [0_usize; 4];
    let mut raw_defects = Vec::new();
    let mut defects = Vec::new();
    for row in all_rows() {
        let raw_status = status_of(&row, true);
        let status = status_of(&row, false);
        raw_counts[bucket(raw_status)] += 1;
        counts[bucket(status)] += 1;
        let (raw_answer, raw_defect) = supports_answer(&row, raw_status, true);
        let (answer, defect) = supports_answer(&row, status, false);
        let line = |status: Status| {
            format!(
                "- {} is {} but `@supports {}` is true. Fix: {}.",
                row.feature,
                status.text(),
                row.supports,
                row.owner
            )
        };
        if raw_defect {
            raw_defects.push(line(raw_status));
        }
        if defect {
            defects.push(line(status));
        }
        let probe = if row.supports.is_empty() {
            "-".to_owned()
        } else {
            format!("`{}`", row.supports)
        };
        let owner = if status == Status::Supported {
            "-"
        } else {
            row.owner
        };
        writeln!(
            table,
            "| {} | {} | {} | {probe} | {raw_answer} | {answer} | {owner} | {} |",
            row.feature,
            raw_status.text(),
            status.text(),
            row.evidence
        )
        .expect("writing to a String");
    }
    format!(
        "Totals with the shim: {}.\n\nTotals for the engine alone: {}.\n\n{table}\n\
         ### `@supports` defects with the shim\n\n{}\n\
         ### `@supports` defects of the engine alone\n\n{}",
        totals(counts),
        totals(raw_counts),
        defect_list(&defects),
        defect_list(&raw_defects),
    )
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
    std::env::var("SPARKLEMOTION_BLESS").is_ok_and(|v| v == "1")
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
        "docs/css-support-matrix.md is stale; run with SPARKLEMOTION_BLESS=1 and review the diff"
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
        let status = status_of(&row, false);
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
fn with_the_shim_no_supports_answer_claims_support_the_engine_and_sparklemotion_lack() {
    for row in all_rows() {
        let status = status_of(&row, false);
        let (answer, defect) = supports_answer(&row, status, false);
        assert!(
            !defect,
            "{} is {} but `@supports {}` answers {answer}; owner {}",
            row.feature,
            status.text(),
            row.supports,
            row.owner
        );
    }
}

/// The ten `@supports` defects the engine has on its own, each now answered as Sparklemotion really
/// behaves, with the task that flips it when the behaviour lands.
#[test]
fn the_engine_supports_defects_are_answered_truthfully_through_the_shim() {
    let doc = probe::bare();
    for (condition, today, owner) in [
        ("selector(:focus-within)", true, "T17 (css-shim)"),
        ("selector(:focus-visible)", true, "T17 (css-shim)"),
        ("selector(:placeholder-shown)", true, "T13 (document-forms)"),
        ("selector(:user-invalid)", true, "T13 (document-forms)"),
        ("selector(:user-valid)", true, "T13 (document-forms)"),
        ("selector(:popover-open)", false, "T19 (window-integration)"),
        ("(position: sticky)", false, "T12 (document-input)"),
        (
            "(animation-timeline: scroll())",
            true,
            "T14 (css-animations)",
        ),
        ("(animation-timeline: view())", true, "T14 (css-animations)"),
        (
            "(counter-increment: c)",
            false,
            "T08 (display-list builder), known gap",
        ),
    ] {
        assert_eq!(
            doc.supports(condition),
            today,
            "`@supports {condition}`: {owner} flips this when the behaviour lands"
        );
        let raw = probe::in_mode(true, || probe::bare().supports(condition));
        assert!(raw, "the engine alone claims `{condition}`");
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
        "font-variation-settings",
        "font-optical-sizing",
        "text-wrap",
        "::before",
        "attr()",
        "clamp()",
        "<video>",
    ] {
        assert!(all.contains(needle), "no matrix row mentions {needle}");
    }
}
