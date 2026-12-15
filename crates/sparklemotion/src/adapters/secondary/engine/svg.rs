//! SVG, parsed and drawn by Sparklemotion rather than by Blitz.
//!
//! Blitz's own SVG support parses with usvg's default options, whose image resolver treats any
//! `href` that is not a `data:` URL as a file path and reads it (`Path::exists`, then
//! `std::fs::read`), with no hook to replace it. A document could make the engine read local
//! files, or block on a FIFO. That support stays compiled out (see `Cargo.toml`).
//!
//! Here usvg (the version GPUI already links) gets options Sparklemotion builds: the string resolver
//! refuses everything, so no `href` ever reaches the file system, and the data resolver takes
//! only PNG, JPEG, GIF and WebP, not nested SVG (which would be parsed with the same options
//! and could hide another `href`), each held to a pixel budget read from its header. A fetched
//! SVG is parsed with DTDs refused. The parsing therefore cannot read files by construction,
//! instead of relying on a sanitizer to catch every form of `href`.
//!
//! Inline `<svg>`: after the cascade, each outermost `<svg>` subtree is written out as SVG
//! source (with `currentColor` resolved against each element's computed `color`) and parsed.
//! The element gets an image of its intrinsic size, so Blitz lays it out like an `<img>`, and
//! the display list draws the parsed tree at the laid-out size and device scale.
//!
//! SVG fetched as an image (`<img src=x.svg>`, `url(x.svg)`): the resource is parsed the same
//! way and handed to Blitz as a PNG of its intrinsic size.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};

use blitz_dom::node::{ImageData, RasterImageData, SpecialElementData};
use blitz_dom::{BaseDocument, LocalName, NodeData, QualName, local_name, ns};
use resvg::tiny_skia;
use usvg::{ImageHrefResolver, ImageKind, Options, Tree, fontdb, roxmltree};

use crate::domain::ids::NodeId;

use super::document::EngineDocument;
use super::error::EngineError;
use super::query::blitz_id;

/// The longest side of an SVG drawing, in device pixels.
const MAX_SIDE: u32 = 4096;
/// The most pixels an SVG drawing or an image embedded in one may have.
const MAX_PIXELS: u64 = 16_777_216;
/// The most XML nodes a fetched SVG may have.
const MAX_NODES: u32 = 100_000;
/// The size of an `<svg>` that says nothing about its size, as in browsers.
const DEFAULT_SIZE: (f32, f32) = (300.0, 150.0);
/// The attribute that marks an `<svg>` Sparklemotion has given an image; its value changes with the
/// source, which makes Blitz lay the element out again.
const MARK: &str = "data-sparklemotion-svg";

/// System fonts for text in SVG, loaded once, on the first SVG with text.
static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    Arc::new(db)
});

/// Blob ids for drawn SVG, kept clear of Blitz's own, which count up from 1.
static NEXT_BLOB: AtomicU64 = AtomicU64::new(1 << 63);

/// The usvg options every SVG is parsed with. Nothing here reads a file.
fn options() -> Options<'static> {
    Options {
        resources_dir: None,
        fontdb: Arc::clone(&FONTS),
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|mime: &str, data: Arc<Vec<u8>>, _: &Options<'_>| {
                embedded_image(mime, data)
            }),
            // An `href` that is not a `data:` URL names a file or a network resource.
            resolve_string: Box::new(|_: &str, _: &Options<'_>| None),
        },
        ..Options::default()
    }
}

/// A raster image embedded as a `data:` URL, when its type is one Sparklemotion draws and its header
/// gives a size within the budget. SVG is refused: it would be parsed again, with its own
/// `href`s.
pub(super) fn embedded_image(mime: &str, data: Arc<Vec<u8>>) -> Option<ImageKind> {
    let kind: fn(Arc<Vec<u8>>) -> ImageKind = match mime {
        "image/png" => ImageKind::PNG,
        "image/jpeg" | "image/jpg" => ImageKind::JPEG,
        "image/gif" => ImageKind::GIF,
        "image/webp" => ImageKind::WEBP,
        _ => return None,
    };
    let (width, height) = image::ImageReader::new(Cursor::new(data.as_slice()))
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    (u64::from(width) * u64::from(height) <= MAX_PIXELS).then(|| kind(data))
}

/// Parses SVG source with DTDs refused and the node count bounded.
pub(super) fn parse(source: &str) -> Option<Tree> {
    let xml = roxmltree::Document::parse_with_options(
        source,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_NODES,
            entity_resolver: None,
        },
    )
    .ok()?;
    Tree::from_xmltree(&xml, &options()).ok()
}

/// A length attribute in CSS pixels: a number, or a number of `px`.
fn length(value: Option<&str>) -> Option<f32> {
    let value = value?.trim();
    let number = value.strip_suffix("px").unwrap_or(value).trim();
    number
        .parse::<f32>()
        .ok()
        .filter(|n| n.is_finite() && *n > 0.0)
}

/// The width and height of a `viewBox`.
fn view_box(value: Option<&str>) -> Option<(f32, f32)> {
    let parts: Vec<f32> = value?
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|p| !p.is_empty())
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    match parts.as_slice() {
        [_, _, w, h] if w.is_finite() && h.is_finite() && *w > 0.0 && *h > 0.0 => Some((*w, *h)),
        _ => None,
    }
}

/// The size an `<svg>` takes when CSS does not size it: its `width` and `height`, the other
/// one from the `viewBox` ratio when only one is given, the `viewBox` size when neither is,
/// and 300 by 150 otherwise. Each side is held to [1, 4096].
pub(super) fn intrinsic_size(
    width: Option<&str>,
    height: Option<&str>,
    view: Option<&str>,
) -> (u32, u32) {
    let ratio = view_box(view).map(|(w, h)| w / h);
    let (w, h) = match (length(width), length(height), ratio) {
        (Some(w), Some(h), _) => (w, h),
        (Some(w), None, Some(r)) => (w, w / r),
        (None, Some(h), Some(r)) => (h * r, h),
        (Some(w), None, None) => (w, DEFAULT_SIZE.1),
        (None, Some(h), None) => (DEFAULT_SIZE.0, h),
        (None, None, _) => view_box(view).unwrap_or(DEFAULT_SIZE),
    };
    (side(w), side(h))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "the value is clamped to [1, 4096] first"
)]
const fn side(value: f32) -> u32 {
    value.round().clamp(1.0, MAX_SIDE as f32) as u32
}

/// `tree` drawn into `width` by `height` pixels, scaled to fit and centred (the default
/// `preserveAspectRatio`), as straight-alpha RGBA. `None` over the pixel budget.
#[expect(clippy::cast_precision_loss, reason = "sides are at most 4096")]
pub(super) fn render(tree: &Tree, width: u32, height: u32) -> Option<Vec<u8>> {
    if width > MAX_SIDE || height > MAX_SIDE || u64::from(width) * u64::from(height) > MAX_PIXELS {
        return None;
    }
    let mut pixmap = tiny_skia::Pixmap::new(width, height)?;
    let size = tree.size();
    let scale = (width as f32 / size.width()).min(height as f32 / size.height());
    let dx = size.width().mul_add(-scale, width as f32) / 2.0;
    let dy = size.height().mul_add(-scale, height as f32) / 2.0;
    let transform = tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    let mut out = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Some(out)
}

/// A fetched resource that is SVG (or gzipped SVG), as PNG bytes of its intrinsic size.
/// `None` for anything else, which goes on as it is: bytes that do not parse as SVG here are
/// never parsed as SVG anywhere, since Blitz's SVG support is compiled out.
pub(super) fn transcode(bytes: &[u8]) -> Option<Vec<u8>> {
    let unzipped;
    let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
        unzipped = usvg::decompress_svgz(bytes).ok()?;
        unzipped.as_slice()
    } else {
        bytes
    };
    let text = std::str::from_utf8(bytes).ok()?;
    if !text.contains("<svg") {
        return None;
    }
    let xml = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: MAX_NODES,
            entity_resolver: None,
        },
    )
    .ok()?;
    let root = xml.root_element();
    if root.tag_name().name() != "svg" {
        return None;
    }
    let (width, height) = intrinsic_size(
        root.attribute("width"),
        root.attribute("height"),
        root.attribute("viewBox"),
    );
    let tree = Tree::from_xmltree(&xml, &options()).ok()?;
    let pixels = render(&tree, width, height)?;
    let image = image::RgbaImage::from_raw(width, height, pixels)?;
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// An `<svg>` element Sparklemotion parsed.
struct Entry {
    /// Hash of the source it was parsed from.
    hash: u64,
    /// `None` when the source did not parse: the element keeps its size and draws nothing.
    tree: Option<Arc<Tree>>,
}

/// A drawing of an `<svg>` at one size.
#[derive(Clone)]
pub(super) struct Drawing {
    pub(super) blob: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) pixels: Arc<Vec<u8>>,
}

/// The inline `<svg>` elements of a document and their drawings.
#[derive(Default)]
pub(super) struct SvgStore {
    entries: HashMap<blitz_dom::NodeId, Entry>,
    /// Drawings by element, source hash and size. Only the latest size of each element is
    /// kept, so a resize does not pile them up.
    drawings: RefCell<HashMap<blitz_dom::NodeId, (u64, Drawing)>>,
}

impl SvgStore {
    /// The drawing of `node` at `width` by `height` device pixels, drawn now if it was not
    /// drawn at that size. `None` for an element that is not an inline `<svg>` Sparklemotion parsed.
    pub(super) fn drawing(
        &self,
        node: blitz_dom::NodeId,
        width: u32,
        height: u32,
    ) -> Option<Drawing> {
        let entry = self.entries.get(&node)?;
        let tree = entry.tree.as_ref()?;
        let mut drawings = self.drawings.borrow_mut();
        if let Some((hash, drawing)) = drawings.get(&node)
            && *hash == entry.hash
            && drawing.width == width
            && drawing.height == height
        {
            return Some(drawing.clone());
        }
        let drawing = Drawing {
            blob: NEXT_BLOB.fetch_add(1, Ordering::Relaxed),
            width,
            height,
            pixels: Arc::new(render(tree, width, height)?),
        };
        drawings.insert(node, (entry.hash, drawing.clone()));
        Some(drawing)
    }

    /// True when `node` is an inline `<svg>` Sparklemotion parsed (whether or not it drew anything).
    pub(super) fn holds(&self, node: blitz_dom::NodeId) -> bool {
        self.entries.contains_key(&node)
    }
}

/// `rgba(..)` of an element's computed `color`.
fn computed_color(node: &blitz_dom::Node) -> Option<String> {
    let style = node.primary_styles()?;
    let color = style
        .clone_color()
        .to_color_space(style::color::ColorSpace::Srgb);
    let [r, g, b, a] = *color.raw_components();
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round();
    Some(format!(
        "rgba({},{},{},{})",
        byte(r),
        byte(g),
        byte(b),
        a.clamp(0.0, 1.0)
    ))
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
}

/// SVG element names with capitals, as the HTML parser restores them ("adjust SVG tag names").
/// Elements made through the mutation API arrive in lower case.
const TAGS: &[&str] = &[
    "altGlyph",
    "altGlyphDef",
    "altGlyphItem",
    "animateColor",
    "animateMotion",
    "animateTransform",
    "clipPath",
    "feBlend",
    "feColorMatrix",
    "feComponentTransfer",
    "feComposite",
    "feConvolveMatrix",
    "feDiffuseLighting",
    "feDisplacementMap",
    "feDistantLight",
    "feDropShadow",
    "feFlood",
    "feFuncA",
    "feFuncB",
    "feFuncG",
    "feFuncR",
    "feGaussianBlur",
    "feImage",
    "feMerge",
    "feMergeNode",
    "feMorphology",
    "feOffset",
    "fePointLight",
    "feSpecularLighting",
    "feSpotLight",
    "feTile",
    "feTurbulence",
    "foreignObject",
    "glyphRef",
    "linearGradient",
    "radialGradient",
    "textPath",
];

/// SVG attribute names with capitals ("adjust SVG attributes").
const ATTRIBUTES: &[&str] = &[
    "attributeName",
    "attributeType",
    "baseFrequency",
    "baseProfile",
    "calcMode",
    "clipPathUnits",
    "diffuseConstant",
    "edgeMode",
    "filterUnits",
    "glyphRef",
    "gradientTransform",
    "gradientUnits",
    "kernelMatrix",
    "kernelUnitLength",
    "keyPoints",
    "keySplines",
    "keyTimes",
    "lengthAdjust",
    "limitingConeAngle",
    "markerHeight",
    "markerUnits",
    "markerWidth",
    "maskContentUnits",
    "maskUnits",
    "numOctaves",
    "pathLength",
    "patternContentUnits",
    "patternTransform",
    "patternUnits",
    "pointsAtX",
    "pointsAtY",
    "pointsAtZ",
    "preserveAlpha",
    "preserveAspectRatio",
    "primitiveUnits",
    "refX",
    "refY",
    "repeatCount",
    "repeatDur",
    "requiredExtensions",
    "requiredFeatures",
    "specularConstant",
    "specularExponent",
    "spreadMethod",
    "startOffset",
    "stdDeviation",
    "stitchTiles",
    "surfaceScale",
    "systemLanguage",
    "tableValues",
    "targetX",
    "targetY",
    "textLength",
    "viewBox",
    "viewTarget",
    "xChannelSelector",
    "yChannelSelector",
    "zoomAndPan",
];

/// `name` as SVG spells it: the entry of `table` it matches without regard to case, or `name`.
fn svg_name<'a>(name: &'a str, table: &[&'static str]) -> &'a str {
    table
        .iter()
        .find(|known| known.eq_ignore_ascii_case(name))
        .map_or(name, |known| known)
}

/// The SVG paint properties the document's CSS can set, with the value each computes to when
/// nothing sets it, as the engine writes it.
const PAINT: [(&str, &str); 11] = [
    ("fill", "rgb(0, 0, 0)"),
    ("stroke", "none"),
    ("stroke-width", "1px"),
    ("fill-opacity", "1"),
    ("stroke-opacity", "1"),
    ("stroke-linecap", "butt"),
    ("stroke-linejoin", "miter"),
    ("stroke-dasharray", "none"),
    ("stroke-dashoffset", "0px"),
    ("fill-rule", "nonzero"),
    ("stroke-miterlimit", "4"),
];

/// An element's computed paint properties, in [`PAINT`] order. `None` for an element the
/// engine has not styled.
type Paint = [String; PAINT.len()];

fn computed_paint(doc: &BaseDocument, node: &blitz_dom::Node) -> Option<Paint> {
    node.primary_styles()?;
    Some(PAINT.map(|(property, _)| local_url(&doc.resolved_style_value(node.id, property))))
}

/// A paint server reference as the SVG names it: the engine resolves `url(#g)` against the
/// document's URL, and the drawing only knows the fragment.
fn local_url(value: &str) -> String {
    match (value.strip_prefix("url(").map(str::trim), value.find('#')) {
        (Some(_), Some(hash)) => {
            let fragment = value
                .get(hash..)
                .unwrap_or_default()
                .trim_end_matches(')')
                .trim_end_matches(['"', '\'']);
            format!("url({fragment})")
        }
        _ => value.to_owned(),
    }
}

/// The paint declarations of an element that the document's CSS sets: on the `<svg>` root,
/// the properties that differ from their initial value; below it, those that differ from the
/// parent's. So a value only inherited never overrides an element's own presentation attribute
/// (`<path fill="red">` inside `svg { fill: blue }` stays red), while a rule that selects the
/// element does, as author CSS outranks presentation attributes.
fn paint_declarations(own: &Paint, parent: Option<&Paint>) -> String {
    let mut out = String::new();
    for (index, ((property, initial), value)) in PAINT.iter().zip(own).enumerate() {
        let inherited = parent.map_or(*initial, |p| p.get(index).map_or("", String::as_str));
        if value != inherited {
            out.push_str(property);
            out.push(':');
            out.push_str(value);
            out.push(';');
        }
    }
    out
}

/// Writes the subtree of `id` as SVG source. Sparklemotion's own `data-sparklemotion-*` attributes are left
/// out, so marking an element does not change its source. The paint properties the document's
/// CSS sets (`fill`, `stroke` and the rest) are written into each element's `style`, because
/// the SVG renderer only reads the markup.
fn write(doc: &BaseDocument, id: blitz_dom::NodeId, root: bool, out: &mut String) {
    write_with(doc, id, root, None, out, &mut Refs::default());
}

/// The fragment references (`url(#g)`, `href="#icon"`) a drawing makes and the ids it defines.
/// A browser resolves a reference against the whole document; the SVG renderer sees one
/// drawing, so what it refers to elsewhere is copied in.
#[derive(Default)]
struct Refs {
    used: Vec<String>,
    defined: std::collections::HashSet<String>,
}

/// The most elements copied into one drawing from elsewhere in the document.
const MAX_COPIED: usize = 64;

impl Refs {
    /// Notes the references in an attribute or style value.
    fn scan(&mut self, name: &str, value: &str) {
        if matches!(name, "href" | "xlink:href")
            && let Some(id) = value.trim().strip_prefix('#')
        {
            self.used.push(id.to_owned());
        }
        let mut rest = value;
        while let Some(at) = rest.find("url(") {
            let after = rest.get(at + 4..).unwrap_or_default();
            let inner = after.split(')').next().unwrap_or_default();
            if let Some(id) = inner.trim().trim_matches(['"', '\'']).strip_prefix('#') {
                self.used.push(id.to_owned());
            }
            rest = after;
        }
    }

    /// The next id used but not defined, if any.
    fn missing(&mut self) -> Option<String> {
        while let Some(id) = self.used.pop() {
            if !id.is_empty() && !self.defined.contains(&id) {
                return Some(id);
            }
        }
        None
    }
}

/// Copies into a `<defs>` the elements the drawing refers to but does not hold, and those
/// they refer to in turn, up to [`MAX_COPIED`].
fn copy_referenced(doc: &BaseDocument, out: &mut String, refs: &mut Refs) {
    let mut copied = 0;
    let mut defs = String::new();
    while copied < MAX_COPIED
        && let Some(id) = refs.missing()
    {
        refs.defined.insert(id.clone());
        let Some(node) = doc.get_element_by_id(&id) else {
            continue;
        };
        write_with(doc, node, false, None, &mut defs, refs);
        copied += 1;
    }
    if !defs.is_empty() {
        out.push_str("<defs>");
        out.push_str(&defs);
        out.push_str("</defs>");
    }
}

fn write_with(
    doc: &BaseDocument,
    id: blitz_dom::NodeId,
    root: bool,
    parent: Option<&Paint>,
    out: &mut String,
    refs: &mut Refs,
) {
    let Some(node) = doc.get_node(id) else {
        return;
    };
    match &node.data {
        NodeData::Text(text) => escape(&text.content, out),
        NodeData::Element(element) => {
            let paint = computed_paint(doc, node);
            let declared = paint
                .as_ref()
                .map_or_default(|own| paint_declarations(own, parent));
            let color = computed_color(node);
            out.push('<');
            out.push_str(svg_name(&element.name.local, TAGS));
            if root {
                out.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
                out.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
                // What `currentColor` means where the SVG does not say.
                if let Some(color) = &color {
                    out.push_str(" color=\"");
                    out.push_str(color);
                    out.push('"');
                }
            }
            let mut style = String::new();
            for attr in element.attrs() {
                let local: &str = &attr.name.local;
                if local.starts_with("data-sparklemotion-")
                    || local.starts_with("xmlns")
                    || (root && local == "color")
                {
                    continue;
                }
                let value = match &color {
                    Some(color) if attr.value.contains("currentColor") => {
                        attr.value.replace("currentColor", color)
                    }
                    _ => attr.value.clone(),
                };
                if local == "id" {
                    refs.defined.insert(value.clone());
                }
                let qualified = attr
                    .name
                    .prefix
                    .as_ref()
                    .map_or_else(|| local.to_owned(), |p| format!("{p}:{local}"));
                refs.scan(&qualified, &value);
                // Merged with the CSS paint below, which comes after it and so wins.
                if attr.name.prefix.is_none() && local == "style" {
                    style = value;
                    continue;
                }
                out.push(' ');
                if let Some(prefix) = &attr.name.prefix {
                    out.push_str(prefix);
                    out.push(':');
                }
                out.push_str(svg_name(local, ATTRIBUTES));
                out.push_str("=\"");
                escape(&value, out);
                out.push('"');
            }
            if !declared.is_empty() {
                if !style.is_empty() && !style.trim_end().ends_with(';') {
                    style.push(';');
                }
                style.push_str(&declared);
            }
            refs.scan("style", &style);
            if !style.is_empty() {
                out.push_str(" style=\"");
                escape(&style, out);
                out.push('"');
            }
            out.push('>');
            let inherited = paint.as_ref().or(parent);
            for child in &node.children {
                write_with(doc, *child, false, inherited, out, refs);
            }
            if root {
                copy_referenced(doc, out, refs);
            }
            out.push_str("</");
            out.push_str(svg_name(&element.name.local, TAGS));
            out.push('>');
        }
        _ => {}
    }
}

fn hash_of(source: &str) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

impl EngineDocument {
    /// Parses each outermost `<svg>` whose source changed and gives it an image of its
    /// intrinsic size. Returns true when one changed, which needs one more layout.
    pub(super) fn sync_svgs(&mut self) -> Result<bool, EngineError> {
        let candidates = self.query_selector_all("svg")?;
        let roots: Vec<NodeId> = candidates
            .iter()
            .copied()
            .filter(|node| {
                let mut current = self.parent_element(*node);
                while let Some(parent) = current {
                    if candidates.contains(&parent) {
                        return false;
                    }
                    current = self.parent_element(parent);
                }
                true
            })
            .collect();
        let mut seen = HashSet::with_capacity(roots.len());
        let mut changed = false;
        for root in roots {
            let id = blitz_id(root);
            seen.insert(id);
            let (source, size) = self.guard("sync_svgs", |doc| {
                let mut source = String::new();
                write(doc, id, true, &mut source);
                let element = doc.get_node(id).and_then(|n| n.element_data());
                let attr = |name: LocalName| element.and_then(|e| e.attr(name));
                let size = intrinsic_size(
                    attr(local_name!("width")),
                    attr(local_name!("height")),
                    attr(LocalName::from("viewBox")).or_else(|| attr(LocalName::from("viewbox"))),
                );
                (source, size)
            })?;
            let hash = hash_of(&source);
            if self.svgs.entries.get(&id).is_some_and(|e| e.hash == hash) {
                continue;
            }
            let tree = parse(&source).map(Arc::new);
            self.svgs.entries.insert(id, Entry { hash, tree });
            let (width, height) = size;
            self.guard_mut("sync_svgs", |doc| {
                if let Some(element) = doc.get_node_mut(id).and_then(|n| n.element_data_mut()) {
                    // Only the size is read: the display list draws the tree itself.
                    element.special_data = SpecialElementData::Image(Box::new(ImageData::Raster(
                        RasterImageData::new(width, height, Arc::new(Vec::new())),
                    )));
                }
                let name = QualName::new(None, ns!(), LocalName::from(MARK));
                doc.mutate()
                    .set_attribute(id, name, &format!("{hash:016x}"));
            })?;
            changed = true;
        }
        self.svgs.entries.retain(|id, _| seen.contains(id));
        self.svgs
            .drawings
            .borrow_mut()
            .retain(|id, _| seen.contains(id));
        Ok(changed)
    }
}
