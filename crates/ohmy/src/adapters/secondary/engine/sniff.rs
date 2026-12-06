//! Telling what a loaded resource is from its first bytes, and reading sizes from headers.
//!
//! The fetch interface does not say whether a request is for an image, a font or a
//! stylesheet, so the loader decides from the content. Only headers are read: image
//! dimensions come from the first few bytes of the file, and nothing is decoded.

/// What the first bytes of a resource say it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// A raster image with a header this module can read. `None` when the format is known but
    /// the header is cut short.
    Image(Option<(u64, u64)>),
    /// A font file. `declared` is the uncompressed size a WOFF header promises.
    Font { declared: Option<u64> },
    /// An HTML document, as an `<iframe src>` would fetch.
    Html,
    /// An SVG document.
    Svg,
    /// Anything else, which the caller treats as text if it is valid UTF-8.
    Other,
}

fn get(bytes: &[u8], from: usize, len: usize) -> Option<&[u8]> {
    bytes.get(from..from.checked_add(len)?)
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(get(bytes, at, 4)?.try_into().ok()?))
}

fn le16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(get(bytes, at, 2)?.try_into().ok()?))
}

fn le32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(get(bytes, at, 4)?.try_into().ok()?))
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(get(bytes, at, 2)?.try_into().ok()?))
}

fn byte(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at).map(|b| u32::from(*b))
}

/// Classifies `bytes`.
pub(super) fn classify(bytes: &[u8]) -> Kind {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Kind::Image(be32(bytes, 16).zip(be32(bytes, 20)).map(wide));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let dims = le16(bytes, 6).zip(le16(bytes, 8));
        return Kind::Image(dims.map(|(w, h)| (u64::from(w), u64::from(h))));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        return Kind::Image(jpeg_dimensions(bytes));
    }
    if bytes.starts_with(b"RIFF") && get(bytes, 8, 4) == Some(b"WEBP") {
        return Kind::Image(webp_dimensions(bytes));
    }
    // The DIB header size check keeps text that merely starts with "BM" from reading as a BMP.
    if bytes.starts_with(b"BM")
        && matches!(le32(bytes, 14), Some(12 | 40 | 52 | 56 | 64 | 108 | 124))
    {
        let dims = le32(bytes, 18).zip(le32(bytes, 22));
        // Height is signed in a BMP header; a negative value means top-down rows.
        return Kind::Image(dims.map(|(w, h)| (signed_abs(w), signed_abs(h))));
    }
    if bytes.starts_with(b"wOFF") || bytes.starts_with(b"wOF2") {
        return Kind::Font {
            declared: be32(bytes, 16).map(u64::from),
        };
    }
    if bytes.starts_with(b"OTTO")
        || bytes.starts_with(&[0, 1, 0, 0])
        || bytes.starts_with(b"true")
        || bytes.starts_with(b"ttcf")
    {
        return Kind::Font { declared: None };
    }
    // Gzipped SVG (`.svgz`); other gzip is not parsed as SVG either way.
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return Kind::Svg;
    }
    let text = bytes.trim_ascii_start();
    if text.starts_with(b"<") {
        let lower = svg_prolog_skipped(text).to_ascii_lowercase();
        if lower.starts_with(b"<svg") || text.starts_with(b"<?xml") {
            return Kind::Svg;
        }
        return Kind::Html;
    }
    Kind::Other
}

/// The first 64 bytes after the comments, processing instructions and SVG doctype an SVG
/// file may start with.
fn svg_prolog_skipped(mut text: &[u8]) -> &[u8] {
    for _ in 0..16 {
        let lower = text
            .get(..text.len().min(14))
            .unwrap_or_default()
            .to_ascii_lowercase();
        let end: &[u8] = if lower.starts_with(b"<!--") {
            b"-->"
        } else if lower.starts_with(b"<?") || lower.starts_with(b"<!doctype svg") {
            if lower.starts_with(b"<?") {
                b"?>"
            } else {
                b">"
            }
        } else {
            break;
        };
        let Some(at) = text.windows(end.len()).position(|w| w == end) else {
            break;
        };
        text = text
            .get(at + end.len()..)
            .unwrap_or_default()
            .trim_ascii_start();
    }
    text.get(..text.len().min(64)).unwrap_or_default()
}

fn wide((w, h): (u32, u32)) -> (u64, u64) {
    (u64::from(w), u64::from(h))
}

fn signed_abs(v: u32) -> u64 {
    u64::from(i32::from_le_bytes(v.to_le_bytes()).unsigned_abs())
}

/// Checks that a font file's header is internally consistent: the table directory fits in
/// the file and, for WOFF, the declared length is the real length. This is a sanity check
/// that catches truncated and garbage files; the font parser still validates the tables.
pub(super) fn font_header_is_sound(bytes: &[u8]) -> bool {
    let fits = |header: usize, entry: usize, count: Option<usize>| {
        count
            .is_some_and(|n| n > 0 && n.saturating_mul(entry).saturating_add(header) <= bytes.len())
    };
    let tables = |at| be16(bytes, at).map(usize::from);
    if bytes.starts_with(b"wOFF") || bytes.starts_with(b"wOF2") {
        let header = if bytes.starts_with(b"wOFF") { 44 } else { 48 };
        let length_matches =
            be32(bytes, 8).and_then(|n| usize::try_from(n).ok()) == Some(bytes.len());
        return length_matches && bytes.len() >= header && tables(12).is_some_and(|n| n > 0);
    }
    if bytes.starts_with(b"ttcf") {
        let count = be32(bytes, 8).and_then(|n| usize::try_from(n).ok());
        return fits(12, 4, count);
    }
    fits(12, 16, tables(4))
}

/// Walks the marker segments to the first start-of-frame marker.
fn jpeg_dimensions(bytes: &[u8]) -> Option<(u64, u64)> {
    let mut at = 2;
    loop {
        // Markers are 0xFF followed by a non-0xFF byte; extra 0xFF bytes are padding.
        while bytes.get(at) == Some(&0xff) && bytes.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        if bytes.get(at) != Some(&0xff) {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        let is_frame = matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
        if is_frame {
            let height = be16(bytes, at + 5)?;
            let width = be16(bytes, at + 7)?;
            return Some((u64::from(width), u64::from(height)));
        }
        let standalone = matches!(marker, 0x01 | 0xd0..=0xd9);
        at += 2;
        if !standalone {
            at += usize::from(be16(bytes, at)?);
        }
    }
}

fn webp_dimensions(bytes: &[u8]) -> Option<(u64, u64)> {
    let chunk = get(bytes, 12, 4)?;
    match chunk {
        b"VP8 " => {
            let width = le16(bytes, 26)? & 0x3fff;
            let height = le16(bytes, 28)? & 0x3fff;
            Some((u64::from(width), u64::from(height)))
        }
        b"VP8L" => {
            let b0 = byte(bytes, 21)?;
            let b1 = byte(bytes, 22)?;
            let b2 = byte(bytes, 23)?;
            let b3 = byte(bytes, 24)?;
            let width = 1 + (b0 | ((b1 & 0x3f) << 8));
            let height = 1 + ((b1 >> 6) | (b2 << 2) | ((b3 & 0x0f) << 10));
            Some((u64::from(width), u64::from(height)))
        }
        b"VP8X" => {
            let width = 1 + (byte(bytes, 24)? | (byte(bytes, 25)? << 8) | (byte(bytes, 26)? << 16));
            let height =
                1 + (byte(bytes, 27)? | (byte(bytes, 28)? << 8) | (byte(bytes, 29)? << 16));
            Some((u64::from(width), u64::from(height)))
        }
        _ => None,
    }
}
