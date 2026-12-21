//! A styled HTML page beside native GPUI elements.
//!
//! The window is a native column: a native toolbar, then a row with a native sidebar and the
//! document, then a native status bar. The document fills what is left, follows the window's
//! light or dark appearance through `prefers-color-scheme`, and lays out again when the window
//! is resized. The toolbar buttons edit the document from Rust: one sets a CSS variable, one
//! changes a class.
//!
//! ```text
//! cargo run -p sparklemotion --example document_basic --features document,raster-effects
//! ```

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, MouseButton, SharedString, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, rgb, size,
};
use sparklemotion::adapters::primary::document::{DocumentEvent, HtmlDocument};

/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.document-basic";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - Document";

const PAGE: &str = r#"<!doctype html>
<html>
<body>
  <main>
    <header>
      <h1>Hello from <span class="brand">Sparklemotion</span></h1>
      <p class="lede">This page is HTML and CSS, laid out by the engine and painted by GPUI,
         next to native GPUI elements.</p>
    </header>
    <section class="cards">
      <article class="card">
        <h2>Gradients</h2>
        <p>Multi-stop gradients, rounded corners and shadows.</p>
      </article>
      <article class="card glass">
        <h2>Effects</h2>
        <p>Opacity groups, blur and blend modes.</p>
        <span class="badge">new</span>
      </article>
      <article class="card">
        <h2>Scrolling</h2>
        <div class="scroller">
          <p>One</p><p>Two</p><p>Three</p><p>Four</p><p>Five</p><p>Six</p>
        </div>
      </article>
    </section>
  </main>
</body>
</html>"#;

const STYLE: &str = r"
:root { --accent: #7c5cff; --bg: #f6f5fb; --fg: #1d1b26; --card: #ffffff; }
@media (prefers-color-scheme: dark) {
  :root { --bg: #15141b; --fg: #ecebf3; --card: #211f2b; }
}
html, body { margin: 0; background: var(--bg); color: var(--fg);
  font: 15px/1.5 -apple-system, 'Helvetica Neue', sans-serif; }
main { padding: 24px; }
h1 { margin: 0 0 8px; font-size: 28px; }
.brand { color: var(--accent); }
.lede { margin: 0 0 24px; opacity: .8; max-width: 52ch; }
.cards { display: grid; grid-template-columns: repeat(auto-fill, minmax(180px, 1fr)); gap: 16px; }
.card { position: relative; background: var(--card); border-radius: 14px; padding: 16px;
  box-shadow: 0 6px 20px rgba(0, 0, 0, .12); }
.card h2 { margin: 0 0 6px; font-size: 17px; }
.card p { margin: 0; }
.card:first-child { background: linear-gradient(135deg, var(--accent), #ff7ab6); color: white; }
.glass { opacity: .92; }
.badge { position: absolute; top: 12px; right: 12px; background: var(--accent); color: white;
  font-size: 11px; padding: 2px 8px; border-radius: 999px; }
.scroller { height: 64px; overflow: auto; border-radius: 8px; background: rgba(127, 127, 127, .12);
  padding: 0 8px; }
.scroller p { margin: 4px 0; }
.compact .card { padding: 8px; }
";

const ACCENTS: [&str; 3] = ["#7c5cff", "#0fa37f", "#e8590c"];

struct Shell {
    page: Entity<HtmlDocument>,
    accent: usize,
    compact: bool,
    status: SharedString,
}

impl Shell {
    fn next_accent(&mut self, cx: &mut Context<'_, Self>) {
        self.accent = (self.accent + 1) % ACCENTS.len();
        let accent = ACCENTS.get(self.accent).copied().unwrap_or("#7c5cff");
        let result = self
            .page
            .update(cx, |page, cx| page.set_variable("--accent", accent, cx));
        self.status = match result {
            Ok(()) => format!("--accent: {accent}").into(),
            Err(error) => format!("could not set the accent: {error}").into(),
        };
        cx.notify();
    }

    fn toggle_compact(&mut self, cx: &mut Context<'_, Self>) {
        self.compact = !self.compact;
        let compact = self.compact;
        let handle = self.page.read(cx).handle();
        let result = handle.update(cx, |doc| {
            doc.query_selector("main")?.map_or(Ok(()), |main| {
                doc.toggle_class(main, "compact", Some(compact)).map(drop)
            })
        });
        self.status = match result {
            Ok(()) => format!("compact: {compact}").into(),
            Err(error) => format!("could not change the layout: {error}").into(),
        };
        cx.notify();
    }
}

fn button(label: &'static str) -> gpui::Div {
    div()
        .px_3()
        .py_1()
        .rounded_md()
        .bg(rgb(0x003b_3a4a))
        .text_color(rgb(0x00f0_eff7))
        .cursor_pointer()
        .child(label)
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let toolbar = div()
            .flex()
            .gap_2()
            .p_2()
            .bg(rgb(0x0026_2533))
            .child(button("Accent").on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.next_accent(cx)),
            ))
            .child(button("Compact").on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.toggle_compact(cx)),
            ));
        let sidebar = div()
            .w(px(140.0))
            .p_3()
            .bg(rgb(0x001e_1d29))
            .text_color(rgb(0x00c9_c7d6))
            .child("Native sidebar");
        let body = div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(sidebar)
            // A flex child that holds a document needs `min_h_0` (and `min_w_0`), or a tall
            // document grows the row instead of being clipped to it.
            .child(div().flex_1().min_w_0().min_h_0().child(self.page.clone()));
        let status = div()
            .px_3()
            .py_1()
            .bg(rgb(0x0026_2533))
            .text_color(rgb(0x00a9_a7b6))
            .text_sm()
            .child(self.status.clone());
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(toolbar)
            .child(body)
            .child(status)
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
    let page = HtmlDocument::new(PAGE, STYLE, cx)
        .map_err(|error| Failed(format!("the page did not load: {error}")))?;
    let bounds = Bounds::centered(None, size(px(900.0), px(620.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_string()),
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(WINDOW_TITLE);
            let page = cx.new(|_| page);
            cx.new(|cx| {
                cx.subscribe(&page, |shell: &mut Shell, _, event: &DocumentEvent, cx| {
                    let message = match event {
                        DocumentEvent::ResourceFailed(error) => error.to_string(),
                        DocumentEvent::Failed(error) | DocumentEvent::Warning(error) => {
                            error.clone()
                        }
                        DocumentEvent::Presented { revision: _ }
                        | DocumentEvent::VisibilityChanged(_)
                        | DocumentEvent::ActiveChanged(_)
                        | DocumentEvent::FullscreenChanged(_) => return,
                    };
                    shell.status = message.into();
                    cx.notify();
                })
                .detach();
                Shell {
                    page,
                    accent: 0,
                    compact: false,
                    status: "Resize the window or switch to dark mode.".into(),
                }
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
