//! Blitz's SVG support is compiled out of the engine, because usvg resolves `<image href>` inside
//! any SVG it parses by calling `Path::exists` and `std::fs::read` on the path, with no
//! allowlist, and Blitz offers no way to replace that resolver. Sparklemotion draws SVG itself, with usvg
//! options whose resolver reads no file (`engine/svg.rs`); these tests hold it to that.
//!
//! The detector is a FIFO. Reading a file from an SVG would open it, and opening a FIFO for
//! reading waits for a writer that never comes, so a regression shows up as a document that
//! never finishes loading. Each case runs on its own thread with a deadline, so the test fails
//! instead of hanging with it. With the `svg` feature of blitz-dom turned on, every case below
//! hangs.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use super::support::{MapLoader, options};
use crate::adapters::secondary::engine::{EngineDocument, EngineOptions, Limits};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("sparklemotion-svg-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch directory");
    Scratch(
        crate::adapters::secondary::engine::loader::canonical_scratch(&dir)
            .expect("canonical scratch directory"),
    )
}

fn mkfifo(path: &Path) {
    use std::os::unix::ffi::OsStrExt as _;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("no NUL in a path");
    // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call.
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "{}", std::io::Error::last_os_error());
}

/// Loads, resolves and lays out `html` on a thread and fails if that takes over 60 seconds. The bound is a hang guard: an opened FIFO blocks
/// forever, so a document that finishes at all has not opened it.
fn finishes(html: String, loader: MapLoader) {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let mut doc = EngineDocument::from_html(&html, options(&loader, Limits::default()))
                .expect("loads");
            doc.resolve(0.0).expect("resolves");
            doc.layout_snapshot().expect("snapshot");
            tx.send(()).ok();
        })
        .expect("spawns");
    rx.recv_timeout(Duration::from_secs(60))
        .expect("the document never finished loading: something opened the FIFO");
}

fn svg_with_image(href: &str) -> String {
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' \
         width='10' height='10'><image width='10' height='10' href='{href}' xlink:href='{href}'/>\
         <use href='{href}'/><feImage href='{href}'/></svg>"
    )
}

fn percent_encode(svg: &str) -> String {
    svg.bytes().fold(String::new(), |mut out, b| {
        match b {
            b'<' => out.push_str("%3C"),
            b'>' => out.push_str("%3E"),
            b'#' => out.push_str("%23"),
            b' ' => out.push_str("%20"),
            b'"' => out.push_str("%22"),
            _ => out.push(char::from(b)),
        }
        out
    })
}

#[test]
fn hardening_svg_an_image_href_in_a_data_url_svg_is_never_opened() {
    let dir = scratch("data");
    let pipe = dir.0.join("pipe_keep");
    mkfifo(&pipe);
    let data = percent_encode(&svg_with_image(&pipe.display().to_string()));
    finishes(
        format!("<img src=\"data:image/svg+xml,{data}\" width=10 height=10>"),
        MapLoader::default(),
    );
}

#[test]
fn hardening_svg_an_inline_svg_image_is_never_opened() {
    let dir = scratch("inline");
    let pipe = dir.0.join("pipe_keep");
    mkfifo(&pipe);
    finishes(
        format!(
            "<body>{}</body>",
            svg_with_image(&pipe.display().to_string())
        ),
        MapLoader::default(),
    );
}

#[test]
fn hardening_svg_a_css_background_svg_is_never_opened() {
    let dir = scratch("css");
    let pipe = dir.0.join("pipe_keep");
    mkfifo(&pipe);
    let data = percent_encode(&svg_with_image(&pipe.display().to_string()));
    finishes(
        format!(
            "<style>div{{width:20px;height:20px;background:url(\"data:image/svg+xml,{data}\")}}</style><div></div>"
        ),
        MapLoader::default(),
    );
}

#[test]
fn hardening_svg_an_svg_the_loader_returns_is_never_opened() {
    let dir = scratch("loader");
    let pipe = dir.0.join("pipe_keep");
    mkfifo(&pipe);
    let loader = MapLoader::new([(
        "/pic.svg",
        svg_with_image(&pipe.display().to_string()).into_bytes(),
    )]);
    finishes("<img src=pic.svg width=10 height=10>".to_owned(), loader);
}

#[test]
fn hardening_svg_an_svg_image_is_drawn_without_its_image_href() {
    let loader = MapLoader::new([("/pic.svg", svg_with_image("a.png").into_bytes())]);
    let mut doc = EngineDocument::from_html(
        "<img id=i src=pic.svg width=10 height=10>",
        options(&loader, Limits::default()),
    )
    .expect("loads");
    doc.resolve(0.0).expect("resolves");
    let img = doc.element_by_id("i").expect("img");
    assert_eq!(doc.rect_of(img).expect("box").size.width.0, 10.0);
    assert!(
        !doc.take_resource_errors().iter().any(|e| matches!(
            e,
            crate::adapters::secondary::engine::LoadError::Undecodable {
                what: "image",
                url: _
            }
        )),
        "the SVG decodes, as a PNG Sparklemotion drew"
    );
}

#[test]
fn hardening_svg_the_documents_that_ship_with_sparklemotion_need_no_svg() {
    // The pattern lab pages are the largest documents the project renders. None of them
    // holds an `<svg` or an `.svg` reference.
    let doc = EngineDocument::from_html("<p>no svg here</p>", EngineOptions::default());
    assert!(doc.is_ok());
}
