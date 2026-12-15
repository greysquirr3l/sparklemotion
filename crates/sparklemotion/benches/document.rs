//! The performance benchmarks.
//!
//! Each benchmark measures one shape of work a document does, so a profile says which shape
//! got slower rather than only that a document got slower. The workloads are the ones a real
//! application meets: a long page loading, a list restyling under the pointer, a scroll, an
//! animation running, a blurred panel, the periodic table of the pattern lab, and the
//! scroll-timeline lab with many view timelines live at once.
//!
//! The benchmarks run the engine, not a window: they measure the style and layout work and the
//! display list build, which is what the frame budget is spent on. Painting is measured
//! separately by the allocation gates in `tests/`, which need a real window.
//!
//! Run them with:
//!
//! ```text
//! cargo bench -p sparklemotion --features document
//! ```

pub mod workloads;

use criterion::{Criterion, criterion_group, criterion_main};
use sparklemotion::adapters::secondary::engine::{EngineDocument, EngineError};
use sparklemotion::domain::element_state::ElementState;

/// How many sections the initial-load benchmark's page has.
///
/// A section is a heading and two paragraphs, so the page has roughly two thousand nodes:
/// the benchmark names the size it measures.
const ARTICLE_SECTIONS: usize = 250;

/// How many rows the hover benchmark's list has.
const HOVER_ROWS: usize = 200;

/// How many cards the scroll-timeline benchmark's strip has.
///
/// Each card runs its own `view(inline)` timeline, so this many timelines are live at once.
const TIMELINE_CARDS: usize = 40;

/// The result of a step in a benchmark, or the end of the run.
///
/// A benchmark that cannot do its work must not measure the wrong thing in silence, and it
/// must not panic either: a panic inside a criterion benchmark is reported as a failure of
/// the whole run, with no numbers at all.
fn step<T>(result: Result<T, EngineError>, what: &str) -> T {
    match result {
        Ok(value) => value,
        Err(error) => {
            eprintln!("the {what} workload failed: {error}");
            std::process::exit(1);
        }
    }
}

/// Loads a document of `sections` sections from scratch: parse, style, layout.
///
/// This is what a window pays when it opens a long page.
fn initial_load(c: &mut Criterion) {
    let html = workloads::article(ARTICLE_SECTIONS);
    let css = workloads::ARTICLE_CSS;
    let mut group = c.benchmark_group("initial_load");
    group.bench_function("2000_nodes", |b| b.iter(|| workloads::document(&html, css)));
    group.finish();
}

/// Restyles a list because the pointer moved onto one of its rows.
///
/// The hover is set and then cleared again, so each iteration is a restyle in both
/// directions, which is what moving the pointer across a list costs.
fn hover_restyle(c: &mut Criterion) {
    let html = workloads::hover_list(HOVER_ROWS);
    let css = workloads::HOVER_LIST_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the hover workload does not build: {error}");
            return;
        }
    };
    let mut group = c.benchmark_group("hover");
    group.bench_function("restyle_a_row", |b| {
        b.iter(|| {
            step(
                workloads::set_state(&mut doc, "row40", ElementState::Hover, true),
                "hover",
            );
            step(doc.resolve(0.0), "hover");
            step(
                workloads::set_state(&mut doc, "row40", ElementState::Hover, false),
                "hover",
            );
            step(doc.resolve(0.0), "hover");
        });
    });
    group.finish();
}

/// Scrolls a long page and resolves the animations that follow the offset.
///
/// This is the cost of a scroll: the offset moves, the scroll-driven timelines read the new
/// position, and the display list is rebuilt against it.
fn scroll(c: &mut Criterion) {
    let html = workloads::scroll_page();
    let css = workloads::SCROLL_PAGE_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the scroll workload does not build: {error}");
            return;
        }
    };
    let mut group = c.benchmark_group("scroll");
    group.bench_function("a_page", |b| {
        b.iter(|| {
            step(
                workloads::scroll_by(&mut doc, "scroller", 0.0, 40.0),
                "scroll",
            );
            step(doc.resolve(0.0), "scroll");
            step(doc.build_display_list(), "scroll");
        });
    });
    group.finish();
}

/// Runs an animation that scales a card, resolving it at a later time each iteration.
///
/// This is the cost of an animation: the time moves, the keyframes are bound, and the
/// display list is rebuilt against the new values.
fn transform_animation(c: &mut Criterion) {
    let html = workloads::transform_and_blur();
    let css = workloads::TRANSFORM_BLUR_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the animation workload does not build: {error}");
            return;
        }
    };
    let mut group = c.benchmark_group("animation");
    group.bench_function("transform_scale", |b| {
        b.iter(|| {
            step(doc.resolve(0.016), "animation");
            step(doc.build_display_list(), "animation");
        });
    });
    group.finish();
}

/// Builds the display list of the periodic table, whose 118 cells are all clipped.
///
/// Every cell is a `clip-path` polygon, so every cell is rastered rather than drawn with a
/// GPUI primitive. This is the workload that shows whether the raster cache is doing its job.
fn periodic_table(c: &mut Criterion) {
    let html = workloads::periodic_table();
    let css = workloads::PERIODIC_TABLE_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the periodic table workload does not build: {error}");
            return;
        }
    };
    let mut group = c.benchmark_group("pattern_lab");
    group.bench_function("periodic_table_build", |b| {
        b.iter(|| {
            step(doc.build_display_list(), "periodic table");
        });
    });
    group.bench_function("periodic_table_hover", |b| {
        b.iter(|| {
            step(
                workloads::set_state(&mut doc, "cell60", ElementState::Hover, true),
                "periodic table",
            );
            step(doc.resolve(0.0), "periodic table");
            step(doc.build_display_list(), "periodic table");
            step(
                workloads::set_state(&mut doc, "cell60", ElementState::Hover, false),
                "periodic table",
            );
            step(doc.resolve(0.0), "periodic table");
        });
    });
    group.finish();
}

/// Drives the scroll-timeline lab across its whole scroll range.
///
/// Each step scrolls the strip a little further and resolves, so every one of the live view
/// timelines reads its subject's new position against the scrollport. This is the workload
/// that shows whether a scroll with many animations on it stays inside the frame budget.
fn scroll_timeline_lab(c: &mut Criterion) {
    let html = workloads::view_timeline_strip(TIMELINE_CARDS);
    let css = workloads::VIEW_TIMELINE_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the scroll-timeline workload does not build: {error}");
            return;
        }
    };
    let mut group = c.benchmark_group("scroll_timeline_lab");
    group.bench_function("across_the_whole_range", |b| {
        b.iter(|| {
            for step_index in 0..8u32 {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "the offset is a scroll position in CSS pixels"
                )]
                let offset = step_index as f32 * 100.0;
                step(
                    workloads::scroll_by(&mut doc, "scroller", offset, 0.0),
                    "scroll timeline",
                );
                step(doc.resolve(0.016), "scroll timeline");
                step(doc.build_display_list(), "scroll timeline");
            }
        });
    });
    group.finish();
}

/// Measures the engine's own layers, and prints what the engine says they cost.
///
/// The two benchmarks measure the resolve and the display list build on their own. The
/// printing is not a measurement of its own: it prints the engine's own accounting of a
/// resolve and a build, so a run says how the time was split rather than only how much there
/// was.
fn layer_costs(c: &mut Criterion) {
    let html = workloads::article(ARTICLE_SECTIONS);
    let css = workloads::ARTICLE_CSS;
    let mut doc = match workloads::document(&html, css) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("the layer-cost workload does not build: {error}");
            return;
        }
    };
    {
        let mut group = c.benchmark_group("layers");
        group.bench_function("resolve", |b| {
            b.iter(|| {
                step(doc.resolve(0.0), "layers");
            });
        });
        group.bench_function("build_display_list", |b| {
            b.iter(|| {
                step(doc.build_display_list(), "layers");
            });
        });
        group.finish();
    }
    report_layer_costs(&mut doc);
}

/// Prints what the engine says a frame cost, layer by layer.
fn report_layer_costs(doc: &mut EngineDocument) {
    step(doc.resolve(0.0), "layer costs");
    let wall = std::time::Instant::now();
    step(doc.build_display_list(), "layer costs");
    let wall = wall.elapsed();
    let cost = doc.take_layer_cost();
    println!("layer costs for a {ARTICLE_SECTIONS}-section page");
    println!("  resolve:       {:?}", cost.resolve);
    println!("  build:         {:?}", cost.build);
    println!("  build (wall):  {wall:?}");
    println!("  total:         {:?}", cost.resolve + cost.build);
}

criterion_group!(
    benches,
    initial_load,
    hover_restyle,
    scroll,
    transform_animation,
    periodic_table,
    scroll_timeline_lab,
    layer_costs,
);
criterion_main!(benches);
