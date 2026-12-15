//! What a document asks of its window: drag regions, a material, and whether its background
//! lets that material show.

use crate::domain::geometry::Rect;
use crate::domain::window::{AppRegion, WindowMaterial};

use super::document::EngineDocument;
use super::error::EngineError;

/// The custom properties the CSS shim moves `app-region` to.
const APP_REGION: [&str; 2] = [
    "--sparklemotion-app-region",
    "--sparklemotion--webkit-app-region",
];

impl EngineDocument {
    /// Each element's `app-region` (or `-webkit-app-region`) with its border box, in tree
    /// order. Call [`resolve`](Self::resolve) first.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::EnginePanic`] or [`EngineError::Poisoned`].
    pub fn app_regions(&self) -> Result<Vec<(Rect, AppRegion)>, EngineError> {
        let mut regions = Vec::new();
        for node in self.query_selector_all("*")? {
            let region = APP_REGION.iter().find_map(|property| {
                self.computed_style(node, property)
                    .ok()
                    .and_then(|value| AppRegion::parse(&value))
            });
            if let Some(region) = region
                && let Ok(rect) = self.rect_of(node)
            {
                regions.push((rect, region));
            }
        }
        Ok(regions)
    }

    /// The material `<meta name="sparklemotion-window-material" content="..">` asks for, if any.
    #[must_use]
    pub fn window_material(&self) -> Option<WindowMaterial> {
        let meta = self
            .query_selector("meta[name=sparklemotion-window-material]")
            .ok()
            .flatten()?;
        let content = self.attribute(meta, "content").ok().flatten()?;
        WindowMaterial::parse(&content)
    }

    /// True when the canvas background (the root's, or the body's when the root has none) is
    /// opaque, which hides a window material behind the document. Call
    /// [`resolve`](Self::resolve) first.
    #[must_use]
    pub fn canvas_is_opaque(&self) -> bool {
        let colour = |selector: &str| {
            let node = self.query_selector(selector).ok().flatten()?;
            self.computed_style(node, "background-color").ok()
        };
        let canvas = colour(":root")
            .filter(|c| !is_transparent(c))
            .or_else(|| colour("body"));
        canvas.is_some_and(|c| is_opaque(&c))
    }
}

/// True for a computed colour with no alpha at all.
fn is_transparent(colour: &str) -> bool {
    alpha(colour).is_some_and(|a| a <= 0.0)
}

/// True for a computed colour that is fully opaque.
fn is_opaque(colour: &str) -> bool {
    alpha(colour).is_some_and(|a| a >= 1.0)
}

/// The alpha of a computed colour as Stylo serialises it: `rgb(..)` is opaque, `rgba(r, g, b,
/// a)` carries it, `transparent` is zero. `None` for another form.
fn alpha(colour: &str) -> Option<f32> {
    let colour = colour.trim();
    if colour.eq_ignore_ascii_case("transparent") {
        return Some(0.0);
    }
    if colour.starts_with("rgb(") {
        return Some(1.0);
    }
    let inner = colour.strip_prefix("rgba(")?.strip_suffix(')')?;
    inner.rsplit(',').next()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::secondary::engine::{EngineOptions, Limits};

    fn page(html: &str) -> EngineDocument {
        let mut doc = EngineDocument::from_html(
            html,
            EngineOptions::default().with_limits(Limits::default()),
        )
        .expect("parses");
        doc.resolve(0.0).expect("resolves");
        doc
    }

    #[test]
    fn window_app_regions_are_read_in_tree_order() {
        let doc = page(
            "<body style='margin:0'><header style='app-region:drag;height:30px'>\
             <button style='-webkit-app-region:no-drag'>x</button></header><p>body</p></body>",
        );
        let regions = doc.app_regions().expect("reads");
        assert_eq!(regions.len(), 2, "{regions:?}");
        assert_eq!(regions.first().map(|r| r.1), Some(AppRegion::Drag));
        assert_eq!(regions.get(1).map(|r| r.1), Some(AppRegion::NoDrag));
        assert_eq!(regions.first().map(|r| r.0.size.height.0), Some(30.0));
    }

    #[test]
    fn window_material_comes_from_its_meta_and_the_canvas_must_let_it_show() {
        let glass = page(
            "<meta name=sparklemotion-window-material content=blurred>\
             <style>html { background: rgba(255,255,255,0.6) }</style>",
        );
        assert_eq!(glass.window_material(), Some(WindowMaterial::Blurred));
        assert!(!glass.canvas_is_opaque());
        let solid = page(
            "<meta name=sparklemotion-window-material content=mica><style>body { background: #fff }</style>",
        );
        assert_eq!(solid.window_material(), Some(WindowMaterial::Mica));
        assert!(
            solid.canvas_is_opaque(),
            "the body's background is the canvas's"
        );
        assert_eq!(page("<p>plain</p>").window_material(), None);
    }

    #[test]
    fn window_colour_alpha_follows_the_serialised_form() {
        assert_eq!(alpha("rgb(1, 2, 3)"), Some(1.0));
        assert_eq!(alpha("rgba(1, 2, 3, 0.5)"), Some(0.5));
        assert_eq!(alpha("transparent"), Some(0.0));
        assert_eq!(alpha("color(srgb 1 0 0)"), None);
    }
}
