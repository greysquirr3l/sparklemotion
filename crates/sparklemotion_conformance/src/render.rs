//! Rendering a fixture offscreen and reading the pixels back.
//!
//! GPUI's `HeadlessAppContext` with the platform text system and the headless renderer draws a real frame
//! without a window on screen, at scale 1 so one CSS pixel is one image pixel, as in WPT and
//! the Chrome references. The view's clock is GPUI's test clock, which stays at its start unless
//! a test advances it, so anything animated is drawn at a fixed time.
//!
//! References were made against Metal and CoreText; on other platforms [`Renderer::new`] fails
//! and the harness reports that it cannot run there.

use std::path::Path;

/// Which way the paint backend draws effects GPUI has no primitive for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// GPUI primitives only; what they cannot draw degrades.
    Native,
    /// GPUI primitives, with the CPU rasteriser for the rest.
    Raster,
}

/// The file URL of an absolute path, with the characters a URL path cannot hold escaped.
///
/// ```
/// use std::path::Path;
/// use sparklemotion_conformance::render::file_url;
///
/// assert_eq!(file_url(Path::new("/a b/c#d.html")), "file:///a%20b/c%23d.html");
/// ```
#[must_use]
pub fn file_url(path: &Path) -> String {
    let mut url = String::from("file://");
    for c in path.to_string_lossy().replace('\\', "/").chars() {
        if c.is_ascii_alphanumeric() || "/-._~:".contains(c) {
            url.push(c);
        } else {
            let mut buffer = [0; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                url.push('%');
                for nibble in [byte >> 4, byte & 0xF] {
                    url.extend(
                        char::from_digit(u32::from(nibble), 16).map(|d| d.to_ascii_uppercase()),
                    );
                }
            }
        }
    }
    if !url.starts_with("file:///") {
        // A Windows path, `C:/...`, needs the third slash.
        url.insert(7, '/');
    }
    url
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub use headless::Renderer;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub use unsupported::Renderer;

#[cfg(any(target_os = "macos", target_os = "linux"))]
mod headless {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;

    use anyhow::{Context as _, Result, anyhow};
    use gpui::{
        AnyElement, AnyWindowHandle, App, AppContext as _, Context, Entity, HeadlessAppContext,
        IntoElement, ParentElement as _, Render, Styled as _, Window, WindowHandle, div, px, size,
        white,
    };
    use image::RgbaImage;
    use sparklemotion::adapters::primary::document::HtmlDocument;
    use sparklemotion::adapters::primary::paint::{DisplayListElement, Painter};
    use sparklemotion::adapters::secondary::engine::{EngineOptions, FileLoader};
    use sparklemotion::adapters::secondary::raster::TinySkiaRasterizer;
    use sparklemotion::domain::display_list::DisplayList;
    use sparklemotion::domain::resources::ResourceTable;

    use super::{Route, file_url};

    /// The most frames a page gets to take in its stylesheets, images and fonts.
    const MAX_FRAMES: usize = 8;

    /// How long a transition started by a recipe's state is given to run out, so the frame
    /// shows the settled state rather than the first frame of the transition.
    const TRANSITION: std::time::Duration = std::time::Duration::from_millis(500);

    /// What a window shows.
    enum Content {
        Page(Entity<HtmlDocument>),
        List {
            list: Arc<DisplayList>,
            resources: Arc<ResourceTable>,
            painter: Rc<RefCell<Painter>>,
        },
    }

    /// A white window with one fixture in it.
    struct Stage {
        content: Content,
    }

    impl Render for Stage {
        fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
            let child: AnyElement = match &self.content {
                Content::Page(page) => page.clone().into_any_element(),
                Content::List {
                    list,
                    resources,
                    painter,
                } => DisplayListElement::new(
                    Arc::clone(list),
                    Arc::clone(resources),
                    Rc::clone(painter),
                )
                .into_any_element(),
            };
            div().size_full().flex().flex_col().bg(white()).child(child)
        }
    }

    /// Renders fixtures. One per thread: GPUI's app is not `Send`.
    pub struct Renderer {
        cx: HeadlessAppContext,
    }

    impl std::fmt::Debug for Renderer {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("Renderer").finish_non_exhaustive()
        }
    }

    impl Renderer {
        /// A headless app with the platform text system and renderer.
        ///
        /// # Errors
        ///
        /// Returns an error when no headless renderer is available.
        pub fn new() -> Result<Self> {
            #[cfg(target_os = "macos")]
            let text: Arc<dyn gpui::PlatformTextSystem> =
                Arc::new(gpui_apple::AppleTextSystem::new());
            #[cfg(target_os = "linux")]
            let text: Arc<dyn gpui::PlatformTextSystem> =
                Arc::new(gpui_wgpu::CosmicTextSystem::new("IBM Plex Sans"));
            if gpui_platform::current_headless_renderer()?.is_none() {
                return Err(anyhow!("no headless renderer on this machine"));
            }
            let cx = HeadlessAppContext::with_platform(
                text,
                Arc::new(()),
                gpui_platform::current_headless_renderer,
            );
            Ok(Self { cx })
        }

        /// Renders the HTML file at `path`, which may load files from below `root`, in a
        /// `width` by `height` viewport.
        ///
        /// # Errors
        ///
        /// Returns an error when the file cannot be read or parsed, or the frame cannot be
        /// captured.
        pub fn html(
            &mut self,
            path: &Path,
            root: &Path,
            viewport: (u32, u32),
        ) -> Result<RgbaImage> {
            self.page(path, root, viewport, &crate::recipe::State::default(), true)
        }

        /// Renders the HTML file at `path` after the reader has done what `state` says: the
        /// page is put into the state, the transitions the state started are given time to
        /// run out, and then the frame is taken.
        ///
        /// # Errors
        ///
        /// Returns an error when the file cannot be read or parsed, the state names something
        /// the page does not have, or the frame cannot be captured.
        pub fn recipe(
            &mut self,
            path: &Path,
            root: &Path,
            viewport: (u32, u32),
            state: &crate::recipe::State,
        ) -> Result<RgbaImage> {
            self.page(path, root, viewport, state, false)
        }

        /// The page at `path`, in `state`, in a `width` by `height` viewport.
        fn page(
            &mut self,
            path: &Path,
            root: &Path,
            viewport: (u32, u32),
            state: &crate::recipe::State,
            scrollbars: bool,
        ) -> Result<RgbaImage> {
            let html = std::fs::read_to_string(path)
                .with_context(|| format!("reading {}", path.display()))?;
            let absolute = std::fs::canonicalize(path)?;
            let options = EngineOptions::default()
                .with_capabilities(HtmlDocument::capabilities())
                .with_base_url(file_url(&absolute))
                .with_loader(FileLoader::new(root)?);
            let page = self
                .cx
                .update(|cx| HtmlDocument::with_options(&html, "", options, cx))?
                .scrollbars(scrollbars);
            let page = self.cx.update(|cx| cx.new(|_| page));
            let shown = page.clone();
            let state = state.clone();
            self.capture(
                viewport,
                move |_| Content::Page(shown),
                move |handle, me| {
                    me.settle(handle, &page)?;
                    if !state.steps.is_empty() {
                        me.cx.update(|cx| crate::recipe::apply(&page, &state, cx))?;
                        // The state may have started a transition; give it time to run out,
                        // so the frame shows the settled state a reader would see.
                        me.cx.advance_clock(TRANSITION);
                        me.settle(handle, &page)?;
                    }
                    Ok(())
                },
            )
        }

        /// Paints `list` with the paint backend alone, through `route`.
        ///
        /// # Errors
        ///
        /// Returns an error when the frame cannot be captured.
        pub fn list(
            &mut self,
            list: DisplayList,
            resources: ResourceTable,
            viewport: (u32, u32),
            route: Route,
        ) -> Result<RgbaImage> {
            let painter = match route {
                Route::Native => Painter::new(),
                Route::Raster => Painter::with_raster(Box::new(TinySkiaRasterizer::new())),
            };
            let content = Content::List {
                list: Arc::new(list),
                resources: Arc::new(resources),
                painter: Rc::new(RefCell::new(painter)),
            };
            self.capture(viewport, move |_| content, |_, _| Ok(()))
        }

        /// Opens a window showing what `content` makes, lets `settle` finish loading, captures
        /// a frame and closes the window.
        fn capture(
            &mut self,
            viewport: (u32, u32),
            content: impl FnOnce(&mut App) -> Content + 'static,
            settle: impl FnOnce(AnyWindowHandle, &mut Self) -> Result<()>,
        ) -> Result<RgbaImage> {
            #[expect(
                clippy::cast_precision_loss,
                reason = "fixture viewports are a few hundred pixels"
            )]
            let (w, h) = (viewport.0 as f32, viewport.1 as f32);
            let window: WindowHandle<Stage> =
                self.cx.open_window(size(px(w), px(h)), |_, cx| {
                    let content = content(cx);
                    cx.new(|_| Stage { content })
                })?;
            let handle: AnyWindowHandle = window.into();
            self.cx.simulate_window_scale_factor_change(handle, 1.0);
            let result = settle(handle, self)
                .and_then(|()| self.frame(handle))
                .and_then(|()| self.cx.capture_screenshot(handle));
            self.cx
                .update_window(handle, |_, window, _| window.remove_window())?;
            self.cx.run_until_parked();
            result
        }

        /// Draws one frame.
        fn frame(&mut self, handle: AnyWindowHandle) -> Result<()> {
            self.cx
                .update_window(handle, |_, window, _| window.refresh())?;
            self.cx.run_until_parked();
            Ok(())
        }

        /// Draws frames until the page has taken in every resource it loaded.
        fn settle(&mut self, handle: AnyWindowHandle, page: &Entity<HtmlDocument>) -> Result<()> {
            for _ in 0..MAX_FRAMES {
                self.frame(handle)?;
                let pending = self.cx.update(|cx| {
                    page.read(cx).handle().read(
                        cx,
                        sparklemotion::adapters::secondary::engine::EngineDocument::has_pending_resources,
                    )
                });
                if !pending {
                    return Ok(());
                }
            }
            Ok(())
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod unsupported {
    use std::path::Path;

    use anyhow::{Result, bail};
    use image::RgbaImage;
    use sparklemotion::domain::display_list::DisplayList;
    use sparklemotion::domain::resources::ResourceTable;

    use super::Route;

    /// Stands in for the Metal renderer where there is none.
    #[derive(Debug)]
    pub struct Renderer;

    impl Renderer {
        /// Always fails: the references were made against Metal and CoreText.
        ///
        /// # Errors
        ///
        /// Always.
        pub fn new() -> Result<Self> {
            bail!("the conformance harness renders on macOS only")
        }

        /// Never reached.
        ///
        /// # Errors
        ///
        /// Always.
        pub fn html(&mut self, _: &Path, _: &Path, _: (u32, u32)) -> Result<RgbaImage> {
            bail!("the conformance harness renders on macOS only")
        }

        /// Never reached.
        ///
        /// # Errors
        ///
        /// Always.
        pub fn recipe(
            &mut self,
            _: &Path,
            _: &Path,
            _: (u32, u32),
            _: &crate::recipe::State,
        ) -> Result<RgbaImage> {
            bail!("the conformance harness renders on macOS only")
        }

        /// Never reached.
        ///
        /// # Errors
        ///
        /// Always.
        pub fn list(
            &mut self,
            _: DisplayList,
            _: ResourceTable,
            _: (u32, u32),
            _: Route,
        ) -> Result<RgbaImage> {
            bail!("the conformance harness renders on macOS only")
        }
    }
}
