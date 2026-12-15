//! Hot reload (feature `hot-reload`, for development): stylesheets read from disk and applied
//! again when the file changes, without restarting the app or losing the document's state.
//!
//! The watcher polls the file's size and modification time every 250 ms on GPUI's executor
//! and reads it again when either changes; a new text replaces the stylesheet in place. It
//! needs no file-system notification crate, and the watch ends when the document is dropped.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use gpui::{AppContext as _, Context};

use crate::adapters::secondary::engine::EngineError;

use super::{DocumentEvent, HtmlDocument};

/// How often a watched file is checked.
pub const POLL: Duration = Duration::from_millis(250);

/// Why a stylesheet could not be watched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotReloadError {
    /// The file could not be read.
    #[error("cannot read {path}: {message}")]
    Read {
        /// The file.
        path: PathBuf,
        /// What the system said.
        message: String,
    },
    /// The engine refused the stylesheet.
    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// What identifies a version of the file without reading it.
fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

fn read(path: &Path) -> Result<String, HotReloadError> {
    std::fs::read_to_string(path).map_err(|error| HotReloadError::Read {
        path: path.to_owned(),
        message: error.to_string(),
    })
}

impl HtmlDocument {
    /// Adds the stylesheet at `path`, and applies it again each time the file changes, keeping
    /// the document as it is (form values, scroll offsets, focus). A file that becomes
    /// unreadable or invalid is reported as a [`DocumentEvent`] and the last good text stays.
    ///
    /// ```no_run
    /// # fn watch(page: &gpui::Entity<sparklemotion::adapters::primary::document::HtmlDocument>, cx: &mut gpui::App) {
    /// let watched = page.update(cx, |page, cx| page.watch_stylesheet("ui/app.css", cx));
    /// # let _ = watched;
    /// # }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`HotReloadError::Read`] when the file cannot be read now, and
    /// [`HotReloadError::Engine`] when the engine refuses its text.
    pub fn watch_stylesheet(
        &mut self,
        path: impl Into<PathBuf>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), HotReloadError> {
        let path = path.into();
        let mut seen = stamp(&path);
        let css = read(&path)?;
        let index = self
            .model
            .update(cx, |model, cx| model.add_stylesheet(&css, cx))?;
        let task = cx.spawn(async move |this, cx| {
            let mut applied = css;
            loop {
                cx.background_executor().timer(POLL).await;
                let now = stamp(&path);
                if now == seen {
                    continue;
                }
                seen = now;
                let path_for_read = path.clone();
                let text = cx
                    .background_spawn(async move { read(&path_for_read) })
                    .await;
                let alive = this.update(cx, |page, cx| match text {
                    Ok(text) if text == applied => {}
                    Ok(text) => {
                        let replaced = page
                            .model
                            .update(cx, |model, cx| model.replace_stylesheet(index, &text, cx));
                        match replaced {
                            Ok(()) => applied = text,
                            Err(error) => cx.emit(DocumentEvent::Failed(error.to_string())),
                        }
                    }
                    Err(error) => cx.emit(DocumentEvent::Failed(error.to_string())),
                });
                if alive.is_err() {
                    // The document is gone, and the watch with it.
                    return;
                }
            }
        });
        self.watches.push(task);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[test]
    fn window_hot_reload_applies_a_changed_stylesheet_in_place() {
        let dir = std::env::temp_dir().join(format!("sparklemotion-hot-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let path = dir.join("app.css");
        std::fs::write(&path, "p { color: rgb(255, 0, 0) }").expect("writes");

        let mut cx = TestAppContext::single();
        let page = cx.new(|cx| HtmlDocument::new("<p id=p>hi</p>", "", cx).expect("parses"));
        cx.update(|cx| page.update(cx, |page, cx| page.watch_stylesheet(&path, cx)))
            .expect("watches");
        let colour = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let handle = page.read(cx).handle();
                handle.update(cx, |doc| {
                    doc.resolve(0.0).expect("resolves");
                    let p = doc.element_by_id("p").expect("exists");
                    doc.computed_style(p, "color").expect("styled")
                })
            })
        };
        assert_eq!(colour(&mut cx), "rgb(255, 0, 0)");

        std::fs::write(&path, "p { color: rgb(0, 0, 255); padding: 1px }").expect("writes");
        cx.executor().advance_clock(POLL * 2);
        cx.run_until_parked();
        assert_eq!(colour(&mut cx), "rgb(0, 0, 255)");

        std::fs::remove_file(&path).expect("removes");
        cx.executor().advance_clock(POLL * 2);
        cx.run_until_parked();
        assert_eq!(
            colour(&mut cx),
            "rgb(0, 0, 255)",
            "the last good text stays"
        );
        std::fs::remove_dir_all(&dir).ok();

        let missing = cx.update(|cx| {
            page.update(cx, |page, cx| {
                page.watch_stylesheet(dir.join("none.css"), cx)
            })
        });
        assert!(matches!(
            missing,
            Err(HotReloadError::Read {
                path: _,
                message: _
            })
        ));
    }
}
