//! Memory use of hostile documents, measured with a counting allocator.
//!
//! This is its own test binary because the allocator is process-wide, and it holds a single
//! test so no other thread allocates while a case is measured.
//!
//! Each hostile case is built first (that allocation is the attacker's input, not the
//! library's), then parsed under default limits while the allocator records the peak of live
//! bytes above the starting level. The library's allowance is the cost of parsing a trivial
//! page, which includes Blitz's one-time font and style setup, plus a small margin.
//!
//! A refusal before any parse is held to 1 KiB. The one exception is a nested `srcdoc`
//! document, whose decoded text is copied once and so is allowed its own size plus 16 KiB.
//!
//! Run with `--nocapture` to see the measured peaks that `docs/security.md` quotes.
#![cfg(feature = "document")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use sparklemotion::adapters::secondary::engine::{
    EmbeddedLoader, EngineDocument, EngineError, EngineOptions, LimitKind, Limits, LoadError,
};

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct Counting;

fn grow(by: usize) {
    let now = CURRENT.fetch_add(by, Ordering::Relaxed).saturating_add(by);
    PEAK.fetch_max(now, Ordering::Relaxed);
}

fn shrink(by: usize) {
    CURRENT.fetch_sub(by, Ordering::Relaxed);
}

// SAFETY: every method forwards to `System` with the caller's layout and arguments unchanged,
// so `System`'s guarantees carry over; the counters are atomics and never touch the memory.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which `System` shares.
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            grow(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as for `alloc`.
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() {
            grow(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` and `layout` come from an earlier call on this allocator, which
        // forwarded to `System`.
        unsafe { System.dealloc(ptr, layout) };
        shrink(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as for `dealloc`, with `new_size` passed through unchanged.
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            shrink(layout.size());
            grow(new_size);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Runs `f` and returns its result with the peak of live bytes it added, in bytes.
fn measure<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let start = CURRENT.load(Ordering::Relaxed);
    PEAK.store(start, Ordering::Relaxed);
    let out = f();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(start);
    (out, peak)
}

const MIB: usize = 1024 * 1024;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn parse(html: &str) -> Result<EngineDocument, EngineError> {
    EngineDocument::from_html(html, EngineOptions::default())
}

/// What parsing a trivial page costs, including Blitz's one-time setup. The first parse pays
/// the one-time part, so the number is taken from the second.
fn baseline() -> usize {
    let _warm = measure(|| parse("<p>x</p>"));
    let (_doc, peak) = measure(|| parse("<p>x</p>"));
    peak
}

/// The limit a parse stopped at, or `None` if it parsed.
fn limit_of(result: Result<EngineDocument, EngineError>) -> Result<Option<LimitKind>, EngineError> {
    match result {
        Ok(_) => Ok(None),
        Err(EngineError::LimitExceeded {
            limit,
            observed: _,
            max: _,
        }) => Ok(Some(limit)),
        Err(other) => Err(other),
    }
}

fn repeat_with(count: usize, f: impl Fn(usize) -> String) -> String {
    (0..count).fold(String::new(), |mut out, i| {
        out.push_str(&f(i));
        out
    })
}

fn refused_before_a_tree_is_built() -> TestResult {
    let base = baseline();
    // About 3.5 MiB, the largest a 4 MiB document allows. Built before measuring. A refusal
    // measured +20 bytes (the error value) for these and +0 for the stylesheets below, so the
    // 1 KiB bound is a real bound and not slack.
    let node_bomb = "<i></i>".repeat(500_000);
    let deep = "<div>".repeat(600_000);
    let attrs = format!("<p{}>", " a=1".repeat(800_000));
    let srcdoc = format!(
        "<iframe srcdoc='{}'></iframe>",
        "&lt;i&gt;&lt;/i&gt;".repeat(150_000)
    );
    let cases = [
        ("node bomb", node_bomb, LimitKind::NodeCount),
        ("deep nesting", deep, LimitKind::DomDepth),
        ("attribute bomb", attrs, LimitKind::AttributeCount),
        ("srcdoc bomb", srcdoc, LimitKind::NodeCount),
    ];
    for (name, html, expected) in cases {
        let (result, peak) = measure(|| limit_of(parse(&html)));
        let result = result?;
        eprintln!(
            "{name}: {} bytes of input, refused as {result:?}, peak +{peak} bytes",
            html.len()
        );
        assert_eq!(result, Some(expected), "{name}");
        // Only a srcdoc value is copied (once, decoded), so the document is allowed one copy
        // of its own size plus a margin for the error value and bookkeeping. The claim is
        // that nothing grows beyond that copy in proportion to the document, not that the
        // copy is exact. Everything else is read in place and gets 1 KiB, except a deep
        // document: the scan keeps the stack of open elements the parser keeps, so it costs
        // that stack, which the depth limit bounds and not the document.
        let allowed = match name {
            "srcdoc bomb" => html.len() + 16 * 1024,
            "deep nesting" => 64 * 1024,
            _ => 1024,
        };
        assert!(
            peak < allowed,
            "{name}: peak {peak} bytes; a refusal before the parse should allocate almost nothing"
        );
    }
    eprintln!("baseline page: peak +{base} bytes");
    Ok(())
}

fn stylesheets_are_refused_without_growing() -> TestResult {
    let mut doc = parse("<p>x</p>")?;
    let bombs = [
        (
            "selector chain",
            format!("{}{{}}", "a ".repeat(500_000)),
            LimitKind::SelectorComplexity,
        ),
        ("nesting", "a{".repeat(500_000), LimitKind::CssNestingDepth),
        ("rules", "a{}".repeat(300_000), LimitKind::CssRules),
        ("size", " ".repeat(3 * MIB), LimitKind::StylesheetBytes),
    ];
    for (name, css, expected) in bombs {
        let (result, peak) = measure(|| doc.add_stylesheet(&css));
        eprintln!("{name}: {} bytes of css, peak +{peak} bytes", css.len());
        assert!(
            matches!(&result, Err(EngineError::LimitExceeded { limit, observed: _, max: _ }) if *limit == expected),
            "{name}: {result:?}"
        );
        assert!(peak < 1024, "{name}: peak {peak} bytes");
    }
    Ok(())
}

fn resources_are_refused_after_reading_only_their_headers() -> TestResult {
    // 100 000 by 100 000 pixels would be 40 GB decoded. The file is 33 bytes.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&100_000_u32.to_be_bytes());
    png.extend_from_slice(&100_000_u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let png: &'static [u8] = Box::leak(png.into_boxed_slice());
    let base = baseline();
    let options = EngineOptions::default()
        .with_base_url("embedded://app/index.html")
        .with_loader(EmbeddedLoader::new([("/huge.png", png)]));
    let (doc, peak) = measure(|| {
        let mut doc =
            EngineDocument::from_html("<img src=huge.png width=100 height=100>", options)?;
        doc.resolve(0.0)?;
        Ok::<_, EngineError>(doc)
    });
    let doc = doc?;
    eprintln!("huge image header: peak +{peak} bytes (baseline page +{base})");
    let errors = doc.take_resource_errors();
    assert!(
        matches!(
            errors.as_slice(),
            [LoadError::LimitExceeded {
                limit: LimitKind::ImagePixels,
                url: _,
                observed: _,
                max: _
            }]
        ),
        "{errors:?}"
    );
    assert!(
        peak < base + 16 * MIB,
        "peak {peak} bytes against a page baseline of {base}"
    );
    Ok(())
}

fn worst_accepted_documents() -> TestResult {
    // Just under the node limit: the most Blitz is ever asked to build for one document.
    let nodes = "<span></span>".repeat(19_000);
    let (doc, peak) = measure(|| parse(&nodes));
    let doc = doc?;
    eprintln!(
        "19 000 spans (about {} KiB of HTML): parse peak +{} MiB",
        nodes.len() / 1024,
        peak / MIB
    );
    assert!(peak < 1024 * MIB, "peak {} MiB", peak / MIB);
    drop(doc);

    // Layout time is not bounded by a limit, only by the node count. 10 000 inline spans
    // (half the limit) take about 0.35 s in a debug build, and time grows faster than the node
    // count (see docs/security.md for release-build numbers).
    let tenth = "<span></span>".repeat(10_000);
    let started = std::time::Instant::now();
    let (doc, _) = measure(|| parse(&tenth));
    let mut doc = doc?;
    let (resolved_ok, resolved) = measure(|| doc.resolve(0.0));
    resolved_ok?;
    eprintln!(
        "10 000 spans, cascade and layout: peak +{} MiB more, {:?}",
        resolved / MIB,
        started.elapsed()
    );
    drop(doc);

    // The deepest allowed page, parsed and laid out. A stack overflow aborts the whole test
    // binary, so reaching the assertions is the check. The default depth limit (128) is sized
    // for release builds on a 1 MiB stack (up to about 6 KiB per level for the worst shapes). A debug build needs about
    // 16 KiB per level, so this runs on a thread with 8 MiB, the size of a Linux or macOS main
    // thread, instead of the 2 MiB a test thread gets.
    let deepest = "<div>".repeat(126);
    let (boxes, peak) = measure(|| {
        std::thread::Builder::new().stack_size(8 * MIB).spawn(
            move || -> Result<usize, EngineError> {
                let mut doc = parse(&deepest)?;
                doc.resolve(0.0)?;
                // A document is not Send, so it is built, used and dropped on this thread.
                Ok(doc.layout_snapshot()?.boxes().len())
            },
        )
    });
    let boxes = boxes?
        .join()
        .map_err(|_| "the deep page's thread panicked")??;
    assert!(boxes >= 126, "{boxes} boxes");
    eprintln!(
        "126 nested divs, parsed and laid out: peak +{} KiB",
        peak / 1024
    );
    assert!(peak < 64 * MIB, "peak {} MiB", peak / MIB);

    // Many attributes on many elements, just under both limits.
    let attrs = repeat_with(127, |i| format!(" a{i}=x"));
    let wide = format!("<p{attrs}></p>").repeat(2_000);
    let (doc, peak) = measure(|| parse(&wide));
    let _doc = doc?;
    eprintln!("2 000 elements of 127 attributes: peak +{} MiB", peak / MIB);
    assert!(peak < 512 * MIB, "peak {} MiB", peak / MIB);

    assert_eq!(Limits::default().get(LimitKind::NodeCount), 20_000);
    Ok(())
}

/// One test, so no other thread allocates while a case is being measured.
#[test]
fn hardening_memory_hostile_documents_stay_within_budget() -> TestResult {
    refused_before_a_tree_is_built()?;
    stylesheets_are_refused_without_growing()?;
    resources_are_refused_after_reading_only_their_headers()?;
    worst_accepted_documents()
}
