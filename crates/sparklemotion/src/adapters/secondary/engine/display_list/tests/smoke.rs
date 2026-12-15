//! An unchecked smoke run over real pages that are not in the repository.

use std::path::Path;

use crate::adapters::secondary::engine::{EngineDocument, EngineOptions};

/// Builds the display list of every `.html` file under `SPARKLEMOTION_FIXTURE_DIR` and checks only that
/// nothing panics, the list is balanced (the type guarantees it), and the item count is
/// plausible for the page. Skips when the variable is not set.
#[test]
fn display_list_smoke_real_pages_build_without_panicking() {
    let Some(dir) = std::env::var_os("SPARKLEMOTION_FIXTURE_DIR") else {
        eprintln!(
            "SPARKLEMOTION_FIXTURE_DIR is not set; skipping the real-page display list smoke test"
        );
        return;
    };
    let mut files: Vec<_> = std::fs::read_dir(Path::new(&dir))
        .expect("the fixture directory is readable")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("html"))
        })
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no .html files under {dir:?}");
    for path in files {
        let source = std::fs::read_to_string(&path).expect("reads the page");
        // The engine is not `Send` and a deep page needs more stack than a test thread has.
        let name = path.display().to_string();
        let handle = std::thread::Builder::new()
            .stack_size(32 * 1024 * 1024)
            .spawn(move || {
                let mut doc = EngineDocument::from_html(&source, EngineOptions::default())
                    .map_err(|e| format!("{name}: {e}"))?;
                doc.resolve(0.0).map_err(|e| format!("{name}: {e}"))?;
                let build = doc
                    .build_display_list()
                    .map_err(|e| format!("{name}: {e}"))?;
                let count = build.list.items().len();
                eprintln!(
                    "{name}: {count} items, {} resources, {:?}",
                    build.resources.len(),
                    build
                        .diagnostics
                        .iter()
                        .map(|d| (d.kind, d.count))
                        .collect::<Vec<_>>()
                );
                if count == 0 || count > 2_000_000 {
                    return Err(format!("{name}: implausible item count {count}"));
                }
                Ok(())
            })
            .expect("spawns");
        handle
            .join()
            .expect("the builder did not panic")
            .unwrap_or_else(|e| panic!("{e}"));
    }
}
