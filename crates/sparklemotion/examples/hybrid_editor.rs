//! A CSS app shell around a native GPUI editor.
//!
//! The window is one document: a CSS grid lays out a toolbar, a sidebar and a main pane, and
//! the main pane holds a `<gpui-view>` slot. A native GPUI editor is mounted in that slot, so
//! the editor is a real GPUI widget (real focus, real key handling, real text) while the shell
//! around it is HTML and CSS.
//!
//! ```text
//! cargo run -p sparklemotion --example hybrid_editor --features document
//! ```

use std::fmt;
use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, KeyDownEvent, MouseButton, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, rgb, size,
};
use sparklemotion::adapters::primary::document::{DocumentEvent, HtmlDocument};

/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.hybrid-editor";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - Hybrid Editor";
const PAGE: &str = r##"<!doctype html>
<html>
<head>
  <style>
    :root {
      --bg: #f6f5fb;
      --fg: #1d1b26;
      --muted: #6c6880;
      --accent: #7c5cff;
      --line: #e3e0ee;
      --panel: #ffffff;
    }
    @media (prefers-color-scheme: dark) {
      :root {
        --bg: #15141b;
        --fg: #ecebf3;
        --muted: #9b97ae;
        --accent: #9b8cff;
        --line: #2c2937;
        --panel: #1e1c26;
      }
    }
    html, body {
      margin: 0;
      height: 100%;
      background: var(--bg);
      color: var(--fg);
      font: 14px/1.5 -apple-system, 'Helvetica Neue', sans-serif;
    }
    #shell {
      display: grid;
      grid-template-columns: 200px 1fr;
      grid-template-rows: 48px 1fr;
      height: 100%;
    }
    #toolbar {
      grid-column: 1 / 3;
      display: flex;
      align-items: center;
      gap: 12px;
      padding: 0 16px;
      background: var(--panel);
      border-bottom: 1px solid var(--line);
    }
    #toolbar h1 {
      margin: 0;
      font-size: 14px;
      font-weight: 600;
    }
    #toolbar .spacer { flex: 1; }
    #toolbar .hint { color: var(--muted); font-size: 12px; }
    #sidebar {
      background: var(--panel);
      border-right: 1px solid var(--line);
      padding: 12px 8px;
      overflow: auto;
    }
    #sidebar h2 {
      margin: 0 0 8px 8px;
      font-size: 11px;
      font-weight: 600;
      letter-spacing: 0.08em;
      text-transform: uppercase;
      color: var(--muted);
    }
    #sidebar a {
      display: block;
      padding: 6px 8px;
      border-radius: 6px;
      color: var(--fg);
      text-decoration: none;
    }
    #sidebar a.active {
      background: var(--accent);
      color: #ffffff;
    }
    #main {
      overflow: hidden;
    }
    gpui-view {
      display: block;
      width: 100%;
      height: 100%;
    }
  </style>
</head>
<body>
  <div id="shell">
    <header id="toolbar">
      <h1>Hybrid</h1>
      <span class="spacer"></span>
      <span class="hint">The editor below is a native GPUI widget.</span>
    </header>
    <nav id="sidebar">
      <h2>Files</h2>
      <a class="active" href="#notes">Notes</a>
      <a href="#drafts">Drafts</a>
      <a href="#archive">Archive</a>
    </nav>
    <main id="main">
      <gpui-view name="editor"></gpui-view>
    </main>
  </div>
</body>
</html>"##;

/// A native GPUI editor: a real focusable widget that takes keystrokes and shows the text it
/// has been given. It is the kind of view a document cannot draw itself, which is why it lives
/// in a slot.
struct Editor {
    text: String,
    focus: FocusHandle,
}

impl Editor {
    fn new(cx: &mut Context<'_, Self>) -> Self {
        Self {
            text: String::new(),
            focus: cx.focus_handle(),
        }
    }

    /// Appends the character the keystroke produced.
    fn insert(&mut self, event: &KeyDownEvent, cx: &mut Context<'_, Self>) {
        let Some(character) = event.keystroke.key_char.clone() else {
            return;
        };
        self.text.push_str(&character);
        cx.notify();
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let focus = self.focus.clone();
        let text = self.text.clone();
        div()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x001e_1c26))
            .text_color(rgb(0x00ec_ebf3))
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.insert(event, cx)))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&focus, cx);
            })
            .child(div().p_4().child(text))
    }
}

/// The window: the document, with the editor mounted in its slot. The document holds the
/// editor's view, so the shell does not need to keep the editor alive itself.
struct Shell {
    page: Entity<HtmlDocument>,
}

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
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
    let page = HtmlDocument::new(PAGE, "", cx)
        .map_err(|error| Failed(format!("the page did not load: {error}")))?;
    let bounds = gpui::Bounds::centered(None, size(px(900.0), px(620.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_string()),
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(WINDOW_TITLE);
            let page = cx.new(|_| page);
            let editor = cx.new(Editor::new);
            if let Err(error) = page.update(cx, |page, cx| page.mount("editor", editor.clone(), cx))
            {
                eprintln!("the editor did not mount: {error}");
            }
            cx.new(|cx| {
                cx.subscribe(&page, |_: &mut Shell, _, event: &DocumentEvent, cx| {
                    if let DocumentEvent::Failed(error) = event {
                        eprintln!("the document failed: {error}");
                        cx.notify();
                    }
                })
                .detach();
                Shell { page }
            })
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

    let failure: Rc<std::cell::RefCell<Option<Failed>>> = Rc::new(std::cell::RefCell::new(None));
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
