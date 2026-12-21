//! T04 spike: what stock GPUI can paint from a custom `gpui::Element`.
//!
//! `PaintSpike` implements `Element` directly and calls `Window` paint
//! methods, so everything here is public API of the pinned `gpui-pre`.
//! Findings are in `docs/spikes/gpui-paint.md`.
//!
//! ```text
//! cargo run --release -p sparklemotion --example spike_paint -- --mode gallery --seconds 10
//! ```
//!
//! Modes: `gallery` (every primitive), `leak`, `evict` and `static` (the
//! 512x512 CPU raster layer with three `RenderImage` lifecycles) and
//! `surface` (NV12 `CVPixelBuffer`, macOS only). Each run prints frame
//! timing and exits after `--seconds`. `spike_paint/rss_probe.sh` samples
//! resident memory around a run.

#![expect(
    clippy::redundant_pub_crate,
    reason = "unreachable_pub rejects plain pub inside these private modules"
)]
#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::suboptimal_flops,
    reason = "pixel and layout arithmetic on small values; precision is not the point of the spike"
)]

#[path = "spike_paint/config.rs"]
mod config;
#[path = "spike_paint/element.rs"]
mod element;
#[path = "spike_paint/error.rs"]
mod error;
#[path = "spike_paint/gallery.rs"]
mod gallery;
#[path = "spike_paint/glyphs.rs"]
mod glyphs;
#[path = "spike_paint/raster.rs"]
mod raster;
#[path = "spike_paint/session.rs"]
mod session;
#[path = "spike_paint/stats.rs"]
mod stats;
#[path = "spike_paint/surface.rs"]
mod surface;

use std::borrow::Cow;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Render, Window, WindowBounds, WindowOptions, div, font, prelude::*, px,
    rgb, size,
};

use config::{Config, Mode};
use element::{Kind, PaintSpike, strategy_for};
use error::SpikeError;
use glyphs::{FAMILY, GlyphRun, TextAssets, load_font};
use raster::RasterLayer;
/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.spike-paint";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - Paint Spike";
use session::Session;
use surface::SurfaceLayer;

/// Root view: the custom element, plus a `div().opacity(0.5)` probe in gallery mode.
struct Spike {
    session: Rc<RefCell<Session>>,
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<'_, Self>) -> impl IntoElement {
        let gallery_mode = self.session.borrow().config.mode == Mode::Gallery;
        let root = div()
            .relative()
            .size_full()
            .bg(rgb(0x000f_1117))
            .child(PaintSpike::new(Kind::Main, Rc::clone(&self.session)));
        if !gallery_mode {
            return root;
        }
        let (left, top, width, height) = gallery::probe_rect();
        root.child(
            div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .h(height)
                .opacity(0.5)
                .child(PaintSpike::new(
                    Kind::OpacityProbe,
                    Rc::clone(&self.session),
                )),
        )
    }
}

/// Registers the font with GPUI and shapes every label and the headline.
fn build_text(bytes: &[u8], cx: &App) -> Result<TextAssets, SpikeError> {
    cx.text_system()
        .add_fonts(vec![Cow::Owned(bytes.to_vec())])
        .map_err(|e| SpikeError(format!("add_fonts: {e}")))?;
    let names = cx.text_system().all_font_names();
    eprintln!(
        "[fonts] has_inter={} count={}",
        names.iter().any(|n| n.contains("Inter")),
        names.len()
    );
    let font_id = cx.text_system().resolve_font(&font(FAMILY));
    let label_size = px(12.0);
    let labels = gallery::LABELS
        .iter()
        .map(|text| GlyphRun::shape(bytes, text, label_size))
        .collect::<Result<Vec<_>, _>>()?;
    let headline = GlyphRun::shape(bytes, "Hamburgefonstiv fi 0123", px(20.0))?;
    Ok(TextAssets {
        font_id,
        labels,
        headline,
    })
}

fn build_session(
    config: Config,
    font_path: Option<&Path>,
    cx: &App,
) -> Result<Session, SpikeError> {
    let text = match load_font(font_path) {
        Some(bytes) => Some(build_text(&bytes, cx)?),
        None => None,
    };
    let surface = match config.mode {
        Mode::Surface | Mode::Gallery => match SurfaceLayer::new() {
            Ok(surface) => Some(surface),
            Err(error) => {
                eprintln!("surface layer unavailable: {error}");
                None
            }
        },
        Mode::RasterLeak | Mode::RasterEvict | Mode::RasterStatic => None,
    };
    Ok(Session::new(
        config,
        RasterLayer::new(strategy_for(config.mode)),
        surface,
        text,
    ))
}

fn main() -> Result<(), SpikeError> {
    // Say which build this is: cargo skips an example whose required features
    // are off and leaves the previous binary in place, so a stale program can
    // answer for the current source.
    eprintln!("[build] sparklemotion {}", env!("SPARKLEMOTION_BUILD"));

    let (config, font_path) = Config::from_args()?;
    let failure: Rc<RefCell<Option<SpikeError>>> = Rc::new(RefCell::new(None));

    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            if cx.text_system().all_font_names().is_empty() {
                eprintln!(
                    "[text] NoopTextSystem detected: GPUI will draw no text; enable font-kit"
                );
            }
            let session = match build_session(config, font_path.as_deref(), cx) {
                Ok(session) => Rc::new(RefCell::new(session)),
                Err(error) => {
                    *failure.borrow_mut() = Some(error);
                    cx.quit();
                    return;
                }
            };
            let watchdog = Rc::clone(&session);
            let window_size = size(px(gallery::WINDOW_WIDTH), px(gallery::WINDOW_HEIGHT));
            let bounds = Bounds::centered(None, window_size, cx);
            let opened = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    app_id: Some(APP_ID.to_string()),
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title(WINDOW_TITLE);
                    cx.new(|_cx| Spike { session })
                },
            );
            if let Err(error) = opened {
                *failure.borrow_mut() = Some(SpikeError(format!("open_window: {error}")));
                cx.quit();
                return;
            }
            // A window that is occluded stops getting frames, so paint alone cannot
            // end the run. The watchdog prints the report and quits regardless.
            cx.spawn(async move |cx| {
                let limit = Duration::from_secs_f32(config.seconds + 3.0);
                cx.background_executor().timer(limit).await;
                if watchdog.borrow_mut().print_report() {
                    println!("[watchdog] deadline passed without a paint; frames stalled");
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
            cx.activate(true);
        }
    });

    failure.borrow_mut().take().map_or(Ok(()), Err)
}
