//! The Pattern Lab pages, in one window, with their scripts re-created as typed Rust handlers.
//!
//! The six pages are the ones in `crates/sparklemotion_conformance/fixtures/pattern_lab/`, copied from
//! the private `pattern_lab` repository. Their scripts are not run: each one is re-created as a
//! typed Rust handler in `handlers.rs`, over the engine's own API.
//!
//! The index page links to the others. The document does not follow a link itself: it emits a
//! typed navigate event, and the example decides, against the allowlisted directory.
//!
//! ```text
//! cargo run -p sparklemotion --example pattern_lab --features document
//! ```

pub mod fonts;
pub mod handlers;
pub mod navigation;

use std::cell::RefCell;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, Render, Subscription, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use sparklemotion::adapters::primary::document::{DomEventKind, HtmlDocument};
use sparklemotion::adapters::secondary::engine::{EngineError, EngineOptions};

use navigation::Target;

/// The page the example opens first.
/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.pattern-lab";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - Pattern Lab";
const INDEX: &str = "index.html";

/// The directory the Pattern Lab pages live in: the conformance crate's fixtures.
///
/// The pages are not part of this crate, so the directory is found next to it. A build of
/// `sparklemotion` on its own has no such directory, and the example says so rather than guessing.
fn fixture_dir() -> Option<PathBuf> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = manifest.join("../sparklemotion_conformance/fixtures/pattern_lab");
    dir.canonicalize().ok()
}

/// The directory the example's own assets live in: this crate's `examples` directory.
fn assets_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
}

/// A document with the lab's font mapped in.
///
/// The pages ask Google Fonts for Inter, and Sparklemotion makes no network requests, so the loader
/// answers that one URL with a local stylesheet.
fn document(html: &str, dir: &Path, cx: &mut App) -> Result<HtmlDocument, Failed> {
    let base = format!("file://{}", dir.join(INDEX).display());
    let options = EngineOptions::default()
        .with_capabilities(HtmlDocument::capabilities())
        .with_base_url(base)
        .with_loader(fonts::LabFonts::new(assets_dir()));
    HtmlDocument::with_options(html, "", options, cx)
        .map_err(|error| Failed(format!("a page did not parse: {error}")))
}

/// The window: the page on show, and the directory its links may reach.
struct Shell {
    page: Entity<HtmlDocument>,
    dir: PathBuf,
    name: String,
    /// The Escape key handler, which the shell keeps for as long as it lives.
    keys: Option<Subscription>,
}

impl Shell {
    /// Opens the page `name` of the lab.
    fn open(&mut self, name: &str, cx: &mut Context<'_, Self>) {
        let path = self.dir.join(name);
        let Ok(html) = std::fs::read_to_string(&path) else {
            return;
        };
        self.name = name.to_string();
        self.page.update(cx, |page, cx| {
            if page.set_html(&html, cx).is_ok() {
                setup(page, cx);
            }
        });
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let name = self.name.clone();
        div()
            .size_full()
            .bg(rgb(0x000a_0e27))
            .child(
                div()
                    .px_3()
                    .py_2()
                    .bg(rgb(0x0013_1836))
                    .text_color(rgb(0x0094_a3b8))
                    .child(name),
            )
            .child(self.page.clone())
    }
}

/// Applies what the page's script did when the page loaded.
///
/// The colour swatch takes the picker's colour as soon as the page is on show.
fn setup(page: &HtmlDocument, cx: &mut Context<'_, HtmlDocument>) {
    let handle = page.handle();
    let Ok(Some(picker)) = handle.read(cx, |doc| doc.query_selector("#color-pick")) else {
        return;
    };
    let Ok(Some(swatch)) = handle.read(cx, |doc| doc.query_selector("#color-swatch")) else {
        return;
    };
    let _ = handle.update(cx, |engine| handlers::show_colour(engine, picker, swatch));
}

/// Registers the handlers the pages need.
///
/// Every handler asks the engine for its nodes when it runs, so a handler for a page that is
/// not on show does nothing.
///
/// # Errors
///
/// Returns the [`EngineError`] of a selector that does not parse.
fn install(
    page: &mut HtmlDocument,
    shell: &Entity<Shell>,
    dir: &Path,
    cx: &mut Context<'_, HtmlDocument>,
) -> Result<(), EngineError> {
    install_pattern_lab(page, cx)?;
    install_periodic_table(page, cx)?;
    install_navigation(page, shell, dir, cx)?;
    Ok(())
}

/// The handlers of the pattern lab page.
///
/// # Errors
///
/// Returns the [`EngineError`] of a selector that does not parse.
fn install_pattern_lab(
    page: &mut HtmlDocument,
    cx: &mut Context<'_, HtmlDocument>,
) -> Result<(), EngineError> {
    let handle = page.handle();

    // The stagger replay button.
    {
        let handle = handle.clone();
        page.on_click(
            "#replay-btn",
            move |_, _, cx| {
                let Ok(Some(list)) = handle.read(cx, |doc| doc.query_selector("#stagger-demo"))
                else {
                    return;
                };
                let _ = handlers::replay_stagger(&handle, list, cx);
            },
            cx,
        )?;
    }

    // The popup toggle.
    {
        let handle = handle.clone();
        page.on_click(
            "#popup-toggle",
            move |_, _, cx| {
                let Ok(Some(panel)) = handle.read(cx, |doc| doc.query_selector("#popup-panel"))
                else {
                    return;
                };
                let _ = handle.update(cx, |engine| handlers::toggle_popup(engine, panel));
            },
            cx,
        )?;
    }

    // The range slider's readout.
    {
        let handle = handle.clone();
        page.on_input(
            "#range-demo",
            move |_, _, cx| {
                let Ok(Some(slider)) = handle.read(cx, |doc| doc.query_selector("#range-demo"))
                else {
                    return;
                };
                let Ok(Some(readout)) = handle.read(cx, |doc| doc.query_selector("#range-val"))
                else {
                    return;
                };
                let _ = handle.update(cx, |engine| {
                    handlers::show_range_value(engine, slider, readout)
                });
            },
            cx,
        )?;
    }

    // The colour picker's swatch.
    {
        page.on_input(
            "#color-pick",
            move |_, _, cx| {
                let Ok(Some(picker)) = handle.read(cx, |doc| doc.query_selector("#color-pick"))
                else {
                    return;
                };
                let Ok(Some(swatch)) = handle.read(cx, |doc| doc.query_selector("#color-swatch"))
                else {
                    return;
                };
                let _ = handle.update(cx, |engine| handlers::show_colour(engine, picker, swatch));
            },
            cx,
        )?;
    }

    Ok(())
}

/// The handlers of the periodic table page.
///
/// # Errors
///
/// Returns the [`EngineError`] of a selector that does not parse.
fn install_periodic_table(
    page: &mut HtmlDocument,
    cx: &mut Context<'_, HtmlDocument>,
) -> Result<(), EngineError> {
    let handle = page.handle();

    // An element of the periodic table.
    {
        let handle = handle.clone();
        page.on_click(
            ".el",
            move |event, _, cx| {
                let Ok(Some(panel)) = handle.read(cx, |doc| doc.query_selector("#detail")) else {
                    return;
                };
                let _ = handle.update(cx, |engine| {
                    handlers::show_element(engine, event.current_target, panel)
                });
            },
            cx,
        )?;
    }

    // A filter button.
    {
        let handle = handle.clone();
        page.on_click(
            ".filter-btn",
            move |event, _, cx| {
                let Ok(buttons) = handle.read(cx, |doc| doc.query_selector_all(".filter-btn"))
                else {
                    return;
                };
                let Ok(elements) = handle.read(cx, |doc| doc.query_selector_all(".el")) else {
                    return;
                };
                let Ok(Some(category)) =
                    handle.read(cx, |doc| doc.data(event.current_target, "cat"))
                else {
                    return;
                };
                let _ = handle.update(cx, |engine| {
                    handlers::filter(engine, &buttons, &elements, event.current_target, &category)
                });
            },
            cx,
        )?;
    }

    // The detail panel's close button.
    {
        page.on_click(
            "#detail-close",
            move |_, _, cx| {
                let Ok(Some(panel)) = handle.read(cx, |doc| doc.query_selector("#detail")) else {
                    return;
                };
                let _ = handle.update(cx, |engine| handlers::close_panel(engine, panel));
            },
            cx,
        )?;
    }

    Ok(())
}

/// The navigation handler: the document emits the event, and the example decides.
///
/// # Errors
///
/// Returns the [`EngineError`] of a selector that does not parse.
fn install_navigation(
    page: &mut HtmlDocument,
    shell: &Entity<Shell>,
    dir: &Path,
    cx: &mut Context<'_, HtmlDocument>,
) -> Result<(), EngineError> {
    let shell = shell.clone();
    let dir = dir.to_path_buf();
    page.on_navigate(
        "a[href]",
        move |event, _window, cx| {
            let DomEventKind::Navigate { href } = &event.kind else {
                return;
            };
            let Target::Page(path) = navigation::resolve(&dir, href) else {
                return;
            };
            let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
                return;
            };
            shell.update(cx, |shell, cx| {
                shell.open(&name, cx);
            });
        },
        cx,
    )?;
    Ok(())
}

#[derive(Debug)]
struct Failed(String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failed {}

fn open(cx: &mut App) -> Result<(), Failed> {
    let Some(dir) = fixture_dir() else {
        return Err(Failed(
            "the pattern_lab fixtures are not next to this crate".to_owned(),
        ));
    };
    let html = std::fs::read_to_string(dir.join(INDEX))
        .map_err(|error| Failed(format!("the index page did not load: {error}")))?;
    let font = fonts::LabFonts::new(assets_dir());
    if !font.font().is_file() {
        eprintln!(
            "the Inter font is missing from crates/sparklemotion/examples/assets/; \
             it is tracked in git, so this checkout is incomplete"
        );
    }
    let page = document(&html, &dir, cx)?;
    let bounds = Bounds::centered(None, size(px(1000.0), px(700.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_string()),
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(WINDOW_TITLE);
            let page = cx.new(|_| page);
            let shell = cx.new(|_| Shell {
                page: page.clone(),
                dir: dir.clone(),
                name: INDEX.to_owned(),
                keys: None,
            });
            // Escape closes the periodic table's detail panel.
            let keys = page.clone();
            let entity = shell.clone();
            shell.update(cx, move |shell, cx| {
                shell.keys = Some(cx.intercept_keystrokes(move |event, _, cx| {
                    let handle = keys.read(cx).handle();
                    let Ok(Some(panel)) = handle.read(cx, |doc| doc.query_selector("#detail"))
                    else {
                        return;
                    };
                    let _ = handle.update(cx, |engine| {
                        handlers::close_on_escape(engine, panel, &event.keystroke.key)
                    });
                }));
                shell.page.update(cx, |page, cx| {
                    let _ = install(page, &entity, &dir, cx);
                });
            });
            shell
        },
    )
    .map(drop)
    .map_err(|error| Failed(format!("could not open a window: {error}")))
}

fn main() -> Result<(), Failed> {
    // Say which build this is: cargo skips an example whose required features
    // are off and leaves the previous binary in place, so a stale program can
    // answer for the current source.
    eprintln!("[build] sparklemotion {}", env!("SPARKLEMOTION_BUILD"));

    let failure: Rc<RefCell<Option<Failed>>> = Rc::new(RefCell::new(None));
    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            if let Err(error) = open(cx) {
                *failure.borrow_mut() = Some(error);
                return;
            }
            cx.activate(true);
        }
    });
    failure.borrow_mut().take().map_or(Ok(()), Err)
}
