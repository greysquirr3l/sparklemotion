//! A tiny TrueType font built in code, so text tests do not depend on the machine's fonts.
//!
//! Every character from space to `~` has an empty outline and a 600 unit advance in a 1000 unit
//! em, the ascent is 800 and the descent 200. Text set in it therefore has the same glyph
//! positions, baseline and line height on every machine, which is what lets the goldens pin
//! where text goes. Fonts are never committed to the repository, so the bytes are made here.
//! [`ttf_boxes`] gives the glyphs a box outline, for the rasteriser's tests.

// Only the engine's and the rasteriser's tests set text.
#![cfg(any(feature = "document", feature = "raster-effects"))]
#![cfg_attr(
    all(feature = "raster-effects", not(feature = "document")),
    expect(dead_code, reason = "the rasteriser's tests use part of the builder")
)]

/// Units per em.
const EM: u16 = 1000;
/// Advance of every glyph, in font units.
pub(super) const ADVANCE: u16 = 600;
/// Ascent in font units.
pub(super) const ASCENT: i16 = 800;
/// Descent in font units, positive.
pub(super) const DESCENT: i16 = 200;
/// The first and last characters the font maps.
const FIRST: u16 = 0x20;
const LAST: u16 = 0x7E;

fn u16s(out: &mut Vec<u8>, values: &[u16]) {
    for v in values {
        out.extend_from_slice(&v.to_be_bytes());
    }
}

fn head(italic: bool) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(&0x0001_0000_u32.to_be_bytes()); // version
    t.extend_from_slice(&0x0001_0000_u32.to_be_bytes()); // revision
    t.extend_from_slice(&0_u32.to_be_bytes()); // checksum adjustment
    t.extend_from_slice(&0x5F0F_3CF5_u32.to_be_bytes()); // magic
    u16s(&mut t, &[0x0003, EM]); // flags, units per em
    t.extend_from_slice(&[0; 16]); // created, modified
    u16s(&mut t, &[0, 0, 0, 0]); // bounding box
    u16s(&mut t, &[u16::from(italic) << 1, 8, 2, 0, 0]); // mac style, ppem, direction, loca, glyph data
    t
}

fn hhea(glyphs: u16) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    t.extend_from_slice(&ASCENT.to_be_bytes());
    t.extend_from_slice(&(-DESCENT).to_be_bytes());
    u16s(&mut t, &[0, ADVANCE, 0, 0, 0, 1, 0, 0]);
    t.extend_from_slice(&[0; 8]); // reserved
    u16s(&mut t, &[0, glyphs]);
    t
}

fn maxp(glyphs: u16) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    u16s(&mut t, &[glyphs, 0, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    t
}

fn hmtx(glyphs: u16) -> Vec<u8> {
    let mut t = Vec::new();
    for _ in 0..glyphs {
        u16s(&mut t, &[ADVANCE, 0]);
    }
    t
}

fn loca(glyphs: u16) -> Vec<u8> {
    let mut t = Vec::new();
    for _ in 0..=glyphs {
        u16s(&mut t, &[0]);
    }
    t
}

/// One format 4 subtable mapping `FIRST..=LAST` to glyphs 1.. in order.
fn cmap() -> Vec<u8> {
    let mut sub = Vec::new();
    // two segments: the mapped range and the 0xFFFF terminator
    let delta = 1_u16.wrapping_sub(FIRST);
    u16s(&mut sub, &[4, 32, 0, 4, 4, 1, 0]); // format, length, language, segCountX2, search..
    u16s(&mut sub, &[LAST, 0xFFFF, 0, FIRST, 0xFFFF, delta, 1, 0, 0]);
    let mut t = Vec::new();
    u16s(&mut t, &[0, 1, 3, 1]);
    t.extend_from_slice(&12_u32.to_be_bytes());
    t.extend_from_slice(&sub);
    t
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_be_bytes).collect()
}

fn name(family: &str) -> Vec<u8> {
    let strings = [(1_u16, family), (2, "Regular")];
    let header = 6 + 12 * strings.len();
    let mut t = Vec::new();
    u16s(&mut t, &[0, 2, u16::try_from(header).unwrap_or(0)]);
    let mut data = Vec::new();
    for (id, s) in strings {
        let bytes = utf16(s);
        u16s(
            &mut t,
            &[
                3,
                1,
                0x409,
                id,
                u16::try_from(bytes.len()).unwrap_or(0),
                u16::try_from(data.len()).unwrap_or(0),
            ],
        );
        data.extend_from_slice(&bytes);
    }
    t.extend_from_slice(&data);
    t
}

fn os2(weight: u16, italic: bool) -> Vec<u8> {
    let mut t = Vec::new();
    u16s(&mut t, &[4, ADVANCE, weight, 5, 0]);
    u16s(&mut t, &[0; 10]); // subscript, superscript, strikeout
    u16s(&mut t, &[0]); // family class
    t.extend_from_slice(&[0; 10]); // panose
    t.extend_from_slice(&[0; 16]); // unicode ranges
    t.extend_from_slice(b"OHMY");
    // fsSelection: bit 0 italic, bit 6 regular, bit 7 use typo metrics
    u16s(
        &mut t,
        &[(if italic { 1 } else { 0x40 }) | 0x80, FIRST, LAST],
    );
    u16s(
        &mut t,
        &[
            ASCENT.unsigned_abs(),
            u16::from_be_bytes((-DESCENT).to_be_bytes()),
            0,
            ASCENT.unsigned_abs(),
            DESCENT.unsigned_abs(),
        ],
    );
    t.extend_from_slice(&[0; 8]); // code page ranges
    u16s(&mut t, &[500, 700, 0, 0x20, 0]);
    t
}

fn post() -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(&0x0003_0000_u32.to_be_bytes());
    t.extend_from_slice(&[0; 4]); // italic angle
    t.extend_from_slice(&(-100_i16).to_be_bytes());
    t.extend_from_slice(&50_i16.to_be_bytes());
    t.extend_from_slice(&1_u32.to_be_bytes());
    t.extend_from_slice(&[0; 16]);
    t
}

/// An `fvar` table with a `wght` axis from 100 through 400 to 900 and no named instances.
pub(super) fn fvar_weight() -> Vec<u8> {
    let mut t = Vec::new();
    u16s(&mut t, &[1, 0, 16, 2, 1, 20, 0, 4]);
    t.extend_from_slice(b"wght");
    for v in [100_u32, 400, 900] {
        t.extend_from_slice(&(v << 16).to_be_bytes());
    }
    u16s(&mut t, &[0, 256]);
    t
}

fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0_u32, |sum, c| {
        let mut word = [0_u8; 4];
        word[..c.len()].copy_from_slice(c);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

/// A font file with the given family name, weight class and italic flag.
pub(super) fn ttf(family: &str, weight: u16, italic: bool) -> Vec<u8> {
    ttf_with(family, weight, italic, Vec::new())
}

/// Where a box glyph's outline sits, in font units: x from 100 to 500, y from 0 to 700.
pub(super) const BOX: [i16; 4] = [100, 0, 500, 700];

/// Like [`ttf`], but every glyph after the space is a filled box ([`BOX`]), so a rasteriser
/// has an outline to draw. Advances and metrics are unchanged.
#[expect(
    clippy::redundant_pub_crate,
    reason = "unreachable_pub forbids plain `pub` in this private module; the document tests use it"
)]
pub(crate) fn ttf_boxes(family: &str) -> Vec<u8> {
    let [x0, y0, x1, y1] = BOX;
    let mut glyph = Vec::new();
    for v in [1, x0, y0, x1, y1, 3, 0] {
        glyph.extend_from_slice(&v.to_be_bytes()); // contours, bbox, end point, no instructions
    }
    glyph.extend_from_slice(&[1; 4]); // four on-curve points, two-byte deltas
    for v in [x0, x1 - x0, 0, x0 - x1, y0, 0, y1 - y0, 0] {
        glyph.extend_from_slice(&v.to_be_bytes());
    }
    glyph.resize(36, 0); // short loca counts in words
    let glyphs = LAST - FIRST + 2;
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    let mut hmtx = Vec::new();
    for id in 0..glyphs {
        u16s(&mut loca, &[u16::try_from(glyf.len() / 2).unwrap_or(0)]);
        // .notdef and the space stay empty.
        if id >= 2 {
            glyf.extend_from_slice(&glyph);
        }
        // A left side bearing that disagrees with the box's x_min would move the outline in
        // readers that follow FreeType's phantom points (skrifa does).
        let lsb = if id >= 2 { x0.unsigned_abs() } else { 0 };
        u16s(&mut hmtx, &[ADVANCE, lsb]);
    }
    u16s(&mut loca, &[u16::try_from(glyf.len() / 2).unwrap_or(0)]);
    ttf_with(
        family,
        400,
        false,
        vec![(b"glyf", glyf), (b"loca", loca), (b"hmtx", hmtx)],
    )
}

/// Like [`ttf`], with more tables added; one with the tag of a default table replaces it.
pub(super) fn ttf_with(
    family: &str,
    weight: u16,
    italic: bool,
    extra: Vec<(&'static [u8; 4], Vec<u8>)>,
) -> Vec<u8> {
    let glyphs = LAST - FIRST + 2;
    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"OS/2", os2(weight, italic)),
        (b"cmap", cmap()),
        (b"glyf", vec![0; 4]),
        (b"head", head(italic)),
        (b"hhea", hhea(glyphs)),
        (b"hmtx", hmtx(glyphs)),
        (b"loca", loca(glyphs)),
        (b"maxp", maxp(glyphs)),
        (b"name", name(family)),
        (b"post", post()),
    ];
    tables.retain(|(tag, _)| !extra.iter().any(|(added, _)| added == tag));
    tables.extend(extra);
    tables.sort_by_key(|(tag, _)| **tag);
    let count = u16::try_from(tables.len()).unwrap_or(0);
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000_u32.to_be_bytes());
    u16s(&mut out, &[count, 128, 3, count * 16 - 128]);
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&checksum(data).to_be_bytes());
        out.extend_from_slice(&u32::try_from(offset).unwrap_or(0).to_be_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend_from_slice(&body);
    out
}
