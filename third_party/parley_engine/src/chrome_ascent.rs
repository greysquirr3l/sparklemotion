// Copyright 2026 the Parley Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ascent adjustment Chrome makes to the Times, Helvetica and Courier families on macOS.
//!
//! Chrome (like Safari) makes those three families taller than their fonts say, so that they
//! match the metrics of their Microsoft counterparts, which are the de facto web standard. It
//! adds `round(0.15 * (ascent + descent))` pixels to the font's rounded ascent, at the size the
//! font is used at. Blink does this in `SimpleFontData::PlatformInit`, where the ascent and the
//! descent are the font's own, rounded to whole pixels first.
//!
//! The rule is per size, because the ascent and the descent are rounded before the extra is
//! computed. A font file cannot carry it: a font file's metrics scale linearly with the size,
//! so one raised ascender cannot match every size. The rule is applied here instead, where the
//! metrics of a font are computed for a size.

use alloc::boxed::Box;
use alloc::string::ToString;
use core::sync::atomic::{AtomicBool, Ordering};

use fontique::Blob;
use skrifa::MetadataProvider;

use crate::shape::shaped_text::FontMetrics;

/// The families Chrome makes taller on macOS.
const FAMILIES: [&str; 3] = ["Times", "Helvetica", "Courier"];

/// Whether the rule is on.
///
/// The rule is off by default: it is what Chrome does on macOS only, and the caller decides
/// where the layout runs.
static ENABLED: AtomicBool = AtomicBool::new(false);

/// Turns the rule on or off.
pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

/// Whether the rule is on.
#[must_use]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// The extra ascent Chrome adds to a font's ascent, in pixels.
///
/// The ascent and the descent are the font's own, already rounded to whole pixels, as Chrome
/// rounds them before it computes the extra.
#[must_use]
pub fn extra_ascent(ascent: f32, descent: f32) -> f32 {
    ((ascent + descent) * 0.15 + 0.5).floor()
}

/// The ascent Chrome gives a font, in pixels: the font's own ascent, raised by the extra.
///
/// The ascent is the distance above the baseline and the descent the distance below it, both
/// in pixels. Chrome rounds the two to whole pixels, computes the extra from them, and adds
/// the extra to the rounded ascent, so the ascent it lays the text out with is a whole number
/// of pixels.
#[must_use]
pub fn raised_ascent(ascent: f32, descent: f32) -> f32 {
    let ascent = ascent.round();
    let descent = descent.abs().round();
    ascent + extra_ascent(ascent, descent)
}

/// Whether the family is one Chrome makes taller on macOS.
#[must_use]
pub fn family_is_taller(family: &str) -> bool {
    FAMILIES.contains(&family)
}

/// The ascent Chrome gives the face in the file at `index`: the ascent the font's own metrics
/// give, raised the way Chrome raises it when the face is one of the families it makes taller.
///
/// The rule is off by default, and the face is read from the name table of its file, so a face
/// of another family keeps the ascent its own metrics give.
///
/// A caller that works the metrics of a font out for itself, rather than out of a shaped run,
/// uses this to give the same ascent the shaped text is drawn with.
#[must_use]
pub fn raised_ascent_for(data: &Blob<u8>, index: u32, ascent: f32, descent: f32) -> f32 {
    if !enabled() {
        return ascent;
    }
    let Some(family) = family_name(data, index) else {
        return ascent;
    };
    if !family_is_taller(&family) {
        return ascent;
    }
    raised_ascent(ascent, descent)
}

impl FontMetrics {
    /// Raises the ascent the way Chrome does on macOS, when the font is one of the families it
    /// makes taller.
    pub(crate) fn apply_chrome_ascent(&mut self, data: &Blob<u8>, index: u32) {
        if !enabled() {
            return;
        }
        let Some(family) = family_name(data, index) else {
            return;
        };
        if !family_is_taller(&family) {
            return;
        }
        // Chrome rounds the ascent and the descent to whole pixels before it computes the
        // extra, and adds the extra to the ascent.
        self.ascent = raised_ascent(self.ascent, self.descent);
    }
}

/// The family name of a font, from the name table of the file it is in.
///
/// The name is looked up once per font: a document lays out many times, and the name table of
/// a font does not change.
fn family_name(data: &Blob<u8>, index: u32) -> Option<Box<str>> {
    #[cfg(feature = "std")]
    {
        if let Some(name) = cache::get(data, index) {
            return name;
        }
    }
    let name = read_family_name(data, index);
    #[cfg(feature = "std")]
    {
        cache::put(data, index, name.clone());
    }
    name
}

/// The family name of the font at `index` in the file, as the name table gives it.
fn read_family_name(data: &Blob<u8>, index: u32) -> Option<Box<str>> {
    let font = skrifa::FontRef::from_index(data.as_ref(), index).ok()?;
    let name = font
        .localized_strings(skrifa::string::StringId::FAMILY_NAME)
        .next()?;
    Some(name.to_string().into_boxed_str())
}

/// The family names of the fonts that have been looked up.
///
/// The cache holds the font data it knows, so that the address of a font's data is never reused
/// by another font while the cache still holds its name.
#[cfg(feature = "std")]
mod cache {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    use alloc::boxed::Box;

    use fontique::Blob;

    /// The family name of each font, by the address of its data and its index in the file.
    static NAMES: OnceLock<Mutex<HashMap<(usize, u32), (Blob<u8>, Option<Box<str>>)>>> =
        OnceLock::new();

    /// The family name of a font, if it has been looked up.
    pub(super) fn get(data: &Blob<u8>, index: u32) -> Option<Option<Box<str>>> {
        let key = (data.as_ref().as_ptr() as usize, index);
        let names = NAMES.get_or_init(|| Mutex::new(HashMap::new()));
        let names = names.lock().ok()?;
        names.get(&key).map(|(_, name)| name.clone())
    }

    /// Remembers the family name of a font.
    pub(super) fn put(data: &Blob<u8>, index: u32, name: Option<Box<str>>) {
        let key = (data.as_ref().as_ptr() as usize, index);
        let names = NAMES.get_or_init(|| Mutex::new(HashMap::new()));
        let Ok(mut names) = names.lock() else {
            return;
        };
        names.insert(key, (data.clone(), name));
    }
}
