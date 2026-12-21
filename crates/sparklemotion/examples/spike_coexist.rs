//! T03 spike: blitz and GPUI in one process.
//!
//! Parses an HTML string with blitz-html, resolves styles and layout through
//! blitz-dom (Stylo, Taffy, Parley), prints the layout tree to stdout, then
//! opens a GPUI window. Blitz types never reach GPUI: only plain numbers and
//! strings cross, so the single shared Taffy copy never sees both sides.

use std::cell::RefCell;
use std::fmt::{self, Write as _};
use std::rc::Rc;

use blitz_dom::{BaseDocument, DocumentConfig, NodeId};
use blitz_html::HtmlDocument;
use gpui::{
    App, Bounds, Context, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    rgb, size,
};

/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.spike-coexist";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - Coexist Spike";
const SAMPLE_HTML: &str = r#"<!doctype html>
<html>
  <head>
    <style>
      body { margin: 0; font-family: sans-serif; }
      .card { display: flex; flex-direction: column; gap: 8px; width: 320px; padding: 16px; border: 2px solid #345; }
      .row { display: flex; justify-content: space-between; height: 24px; }
      p { margin: 0; font-size: 14px; }
    </style>
  </head>
  <body>
    <div class="card">
      <h1>Coexist</h1>
      <div class="row"><span>left</span><span>right</span></div>
      <p>Blitz lays this out. GPUI owns the window.</p>
    </div>
  </body>
</html>"#;

#[derive(Debug)]
enum SpikeError {
    Layout(fmt::Error),
    OpenWindow(String),
}

impl fmt::Display for SpikeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Layout(error) => write!(f, "could not format the layout tree: {error}"),
            Self::OpenWindow(message) => write!(f, "could not open a window: {message}"),
        }
    }
}

impl std::error::Error for SpikeError {}

impl From<fmt::Error> for SpikeError {
    fn from(error: fmt::Error) -> Self {
        Self::Layout(error)
    }
}

/// Writes one line per node: depth-indented label and its resolved box.
fn write_tree(
    document: &BaseDocument,
    id: NodeId,
    depth: usize,
    out: &mut String,
) -> Result<usize, fmt::Error> {
    let Some(node) = document.get_node(id) else {
        return Ok(0);
    };
    // final_layout() panics on text and comment nodes, so only elements get a box.
    if node.is_element() {
        let layout = node.final_layout();
        writeln!(
            out,
            "{:indent$}{} x={} y={} w={} h={}",
            "",
            node.node_debug_str().escape_debug(),
            layout.location.x,
            layout.location.y,
            layout.size.width,
            layout.size.height,
            indent = depth * 2,
        )?;
    } else {
        writeln!(
            out,
            "{:indent$}{}",
            "",
            node.node_debug_str().escape_debug(),
            indent = depth * 2,
        )?;
    }
    let mut count = 1;
    for &child in &node.children {
        count += write_tree(document, child, depth + 1, out)?;
    }
    Ok(count)
}

/// Returns the printed tree and its node count.
fn layout_report() -> Result<(String, usize), fmt::Error> {
    let mut document = HtmlDocument::from_html(SAMPLE_HTML, DocumentConfig::default());
    document.resolve(0.0);
    let mut out = String::new();
    let count = write_tree(&document, document.root_node().id, 0, &mut out)?;
    Ok((out, count))
}

struct Summary {
    text: SharedString,
}

impl Render for Summary {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .justify_center()
            .items_center()
            .bg(rgb(0x001e_1e2e))
            .text_color(rgb(0x00cd_d6f4))
            .child(self.text.clone())
    }
}

fn main() -> Result<(), SpikeError> {
    // Say which build this is: cargo skips an example whose required features
    // are off and leaves the previous binary in place, so a stale program can
    // answer for the current source.
    eprintln!("[build] sparklemotion {}", env!("SPARKLEMOTION_BUILD"));

    let (report, node_count) = layout_report()?;
    println!("{report}");
    println!("layout tree printed: {node_count} nodes");

    let failure: Rc<RefCell<Option<SpikeError>>> = Rc::new(RefCell::new(None));
    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(500.0), px(400.0)), cx);
            let text: SharedString = format!("blitz laid out {node_count} nodes").into();
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some(APP_ID.to_string()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title(WINDOW_TITLE);
                    cx.new(|_cx| Summary { text })
                },
            );
            if let Err(error) = opened {
                *failure.borrow_mut() = Some(SpikeError::OpenWindow(error.to_string()));
                return;
            }
            cx.activate(true);
        }
    });

    failure.borrow_mut().take().map_or(Ok(()), Err)
}
