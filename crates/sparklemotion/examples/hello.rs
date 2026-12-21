//! Opens a window through `gpui_platform::application()`.

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, SharedString, Window, WindowBounds, WindowOptions, div, prelude::*, px,
    rgb, size,
};

/// The window's application identifier. On Wayland this is the compositor's
/// "class" (Hyprland reports it as `class:`), which is what window rules match
/// on, so an app that wants to be matched by the compositor needs one.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion";

/// The window's title. On Wayland this is the toplevel title the compositor
/// shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion";

struct Hello {
    text: SharedString,
}

impl Render for Hello {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .justify_center()
            .items_center()
            .bg(rgb(0x001e_1e2e))
            .text_xl()
            .text_color(rgb(0x00cd_d6f4))
            .child(format!("Hello, {}!", self.text))
    }
}

#[derive(Debug)]
struct OpenWindowFailed(String);

impl fmt::Display for OpenWindowFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "could not open a window: {}", self.0)
    }
}

impl std::error::Error for OpenWindowFailed {}

fn main() -> Result<(), OpenWindowFailed> {
    // Say which build this is: cargo skips an example whose required features
    // are off and leaves the previous binary in place, so a stale program can
    // answer for the current source.
    eprintln!("[build] sparklemotion {}", env!("SPARKLEMOTION_BUILD"));

    let failure: Rc<RefCell<Option<OpenWindowFailed>>> = Rc::new(RefCell::new(None));

    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            if cx.text_system().all_font_names().is_empty() {
                eprintln!(
                    "[text] NoopTextSystem detected: GPUI will draw no text; enable font-kit"
                );
            }
            let bounds = Bounds::centered(None, size(px(500.0), px(400.0)), cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some(APP_ID.to_string()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title(WINDOW_TITLE);
                    cx.new(|_cx| Hello {
                        text: "Sparklemotion".into(),
                    })
                },
            );
            if let Err(error) = opened {
                *failure.borrow_mut() = Some(OpenWindowFailed(error.to_string()));
                return;
            }
            cx.activate(true);
        }
    });

    failure.borrow_mut().take().map_or(Ok(()), Err)
}
