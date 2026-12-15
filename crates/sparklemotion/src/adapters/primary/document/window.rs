//! The window around a document: the material it asks for, the window states it hears about,
//! room for the macOS window buttons, and an element filling a fullscreen window.
//!
//! The document sees its window's state as attributes on its root element, for CSS, and its
//! subscribers get [`DocumentEvent`]s:
//!
//! - `data-sparklemotion-window-hidden` while the window is not presented, with
//!   [`DocumentEvent::VisibilityChanged`];
//! - `data-sparklemotion-window-inactive` while another window is active, with
//!   [`DocumentEvent::ActiveChanged`];
//! - `data-sparklemotion-window-fullscreen` while the window is fullscreen, with
//!   [`DocumentEvent::FullscreenChanged`];
//! - `--window-controls-inset`: the room the macOS window buttons need at the left of a
//!   transparent titlebar (see [`transparent_titlebar`]), zero in fullscreen and elsewhere.

use gpui::{
    Context, Point, TitlebarOptions, Window, WindowBackgroundAppearance, WindowVisibility, px,
};

use crate::adapters::secondary::engine::EngineError;
use crate::domain::ids::NodeId;
use crate::domain::window::{Visibility, WindowMaterial};

use super::{DocumentEvent, HtmlDocument};

/// The width a transparent macOS titlebar leaves for the window buttons, in pixels.
pub const WINDOW_CONTROLS_INSET: f32 = 78.0;

/// The attribute that makes an element fill a fullscreen window (`shim.rs` styles it).
const FULLSCREEN_ELEMENT: &str = "data-sparklemotion-fullscreen-element";

/// Titlebar options for a document that draws its own titlebar.
///
/// The system titlebar is hidden, and on macOS the window buttons sit over the document's
/// top-left corner, which `var(--window-controls-inset)` keeps clear.
///
/// ```no_run
/// use gpui::WindowOptions;
/// use sparklemotion::adapters::primary::document::transparent_titlebar;
///
/// let options = WindowOptions {
///     titlebar: Some(transparent_titlebar()),
///     ..WindowOptions::default()
/// };
/// # let _ = options;
/// ```
#[must_use]
pub const fn transparent_titlebar() -> TitlebarOptions {
    TitlebarOptions {
        title: None,
        appears_transparent: true,
        traffic_light_position: Some(Point::new(px(12.0), px(12.0))),
    }
}

/// What a document last told its window and heard from it.
#[derive(Debug, Default)]
pub(super) struct WindowState {
    /// The document's material has been read and applied.
    material_read: bool,
    /// The material applied; `None` for none.
    material: Option<WindowMaterial>,
    /// An opaque background under the material was reported.
    warned: bool,
    active: Option<bool>,
    fullscreen: Option<bool>,
    visibility: Option<Visibility>,
    /// The element that fills the window while it is fullscreen.
    fullscreen_element: Option<NodeId>,
}

const fn background(material: Option<WindowMaterial>) -> WindowBackgroundAppearance {
    match material {
        None => WindowBackgroundAppearance::Opaque,
        Some(WindowMaterial::Transparent) => WindowBackgroundAppearance::Transparent,
        Some(WindowMaterial::Blurred) => WindowBackgroundAppearance::Blurred,
        Some(WindowMaterial::Mica) => WindowBackgroundAppearance::MicaBackdrop,
        Some(WindowMaterial::MicaAlt) => WindowBackgroundAppearance::MicaAltBackdrop,
    }
}

impl HtmlDocument {
    /// Makes `node` fill the window, and the window fullscreen, as `requestFullscreen` does.
    /// The element goes back to its place when the window leaves fullscreen, through
    /// [`exit_fullscreen`](Self::exit_fullscreen) or the system.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] or [`EngineError::NotAnElement`].
    pub fn request_fullscreen(
        &mut self,
        node: NodeId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.set_fullscreen_element(Some(node), cx)?;
        if !window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        cx.notify();
        Ok(())
    }

    /// Leaves fullscreen, and puts the element that filled the window back in its place.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::NodeNotFound`] when that element is gone.
    pub fn exit_fullscreen(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        self.set_fullscreen_element(None, cx)?;
        if window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        cx.notify();
        Ok(())
    }

    /// The areas that drag the window (`app-region: drag` boxes less their `no-drag`
    /// descendants), in window coordinates, as the last paint registered them with GPUI as
    /// [`WindowControlArea::Drag`](gpui::WindowControlArea::Drag).
    #[must_use]
    pub fn drag_areas(&self, cx: &gpui::App) -> Vec<gpui::Bounds<gpui::Pixels>> {
        self.model.read(cx).painted_drag().to_vec()
    }

    /// The element filling the window while it is fullscreen, if one was asked for.
    #[must_use]
    pub const fn fullscreen_element(&self) -> Option<NodeId> {
        self.window.fullscreen_element
    }

    fn set_fullscreen_element(
        &mut self,
        node: Option<NodeId>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        let old = self.window.fullscreen_element;
        if old == node {
            return Ok(());
        }
        self.handle().update(cx, |doc| {
            if let Some(old) = old
                && doc.attribute(old, FULLSCREEN_ELEMENT).is_ok()
            {
                doc.remove_attribute(old, FULLSCREEN_ELEMENT)?;
            }
            if let Some(node) = node {
                doc.set_attribute(node, FULLSCREEN_ELEMENT, "")?;
            }
            Ok::<(), EngineError>(())
        })?;
        self.window.fullscreen_element = node;
        Ok(())
    }

    /// Brings the window in line with the document and the document with the window. Runs on
    /// every render and on the window's activation, visibility and bounds changes; it writes
    /// only what changed.
    pub(super) fn sync_window(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Err(error) = self.sync_states(window, None, cx) {
            cx.emit(DocumentEvent::Failed(error.to_string()));
        }
        self.sync_material(window, cx);
    }

    /// The window's visibility changed.
    pub(super) fn on_window_visibility(
        &mut self,
        visibility: WindowVisibility,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let visibility = if visibility.is_visible() {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if let Err(error) = self.sync_states(window, Some(visibility), cx) {
            cx.emit(DocumentEvent::Failed(error.to_string()));
        }
    }

    fn sync_states(
        &mut self,
        window: &Window,
        visibility: Option<Visibility>,
        cx: &mut Context<'_, Self>,
    ) -> Result<(), EngineError> {
        let active = window.is_window_active();
        let fullscreen = window.is_fullscreen();
        let visibility = visibility
            .or(self.window.visibility)
            .unwrap_or(Visibility::Visible);
        let state = &self.window;
        let changed_active = state.active != Some(active);
        let changed_fullscreen = state.fullscreen != Some(fullscreen);
        let changed_visibility = state.visibility != Some(visibility);
        if !(changed_active || changed_fullscreen || changed_visibility) {
            return Ok(());
        }
        let first = state.active.is_none();
        if !fullscreen && changed_fullscreen {
            self.set_fullscreen_element(None, cx)?;
        }
        let inset = if cfg!(target_os = "macos") && !fullscreen {
            WINDOW_CONTROLS_INSET
        } else {
            0.0
        };
        self.handle().update(cx, |doc| {
            let root = doc.root().ok_or(EngineError::NodeNotFound(NodeId(0)))?;
            doc.toggle_attribute(root, "data-sparklemotion-window-inactive", Some(!active))?;
            doc.toggle_attribute(
                root,
                "data-sparklemotion-window-fullscreen",
                Some(fullscreen),
            )?;
            doc.toggle_attribute(
                root,
                "data-sparklemotion-window-hidden",
                Some(visibility == Visibility::Hidden),
            )?;
            doc.set_custom_property(root, "--window-controls-inset", &format!("{inset}px"))
        })?;
        self.window.active = Some(active);
        self.window.fullscreen = Some(fullscreen);
        self.window.visibility = Some(visibility);
        // The first sync is the window's state, not a change to it.
        if !first {
            if changed_visibility {
                cx.emit(DocumentEvent::VisibilityChanged(visibility));
            }
            if changed_active {
                cx.emit(DocumentEvent::ActiveChanged(active));
            }
            if changed_fullscreen {
                cx.emit(DocumentEvent::FullscreenChanged(fullscreen));
            }
        }
        Ok(())
    }

    /// Applies the material the document asks for, and warns once when its background would
    /// hide it. A document that asks for none leaves the window as it is, so it can share a
    /// window with native content that set one.
    fn sync_material(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        let handle = self.handle();
        if handle.frame(cx).is_none() {
            return;
        }
        let (material, opaque) =
            handle.read(cx, |doc| (doc.window_material(), doc.canvas_is_opaque()));
        if !self.window.material_read || self.window.material != material {
            if material.is_some() || self.window.material.is_some() {
                window.set_background_appearance(background(material));
            }
            self.window.material_read = true;
            self.window.material = material;
            self.window.warned = false;
        }
        if material.is_some() && opaque && !self.window.warned {
            self.window.warned = true;
            cx.emit(DocumentEvent::Warning(
                "the document asks for a window material, but its root background is opaque \
                 and hides it; give `html` or `body` a translucent background"
                    .to_owned(),
            ));
        }
    }
}
