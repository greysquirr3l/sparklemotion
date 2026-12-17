//! The Google Fonts stylesheet the pages ask for, served from the repository's own Inter.
//!
//! The pages ask for Inter from Google Fonts, and Sparklemotion makes no network requests. The
//! resource loader maps that one URL to a local stylesheet, and serves the font it names.
//! The font file is tracked, at `crates/sparklemotion/examples/assets/`, with
//! its SIL OFL licence beside it: the repository ships the font it tests against.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use sparklemotion::adapters::secondary::engine::{LoadError, ResourceLoader, ResourceUrl};

/// The URL the pages ask Google Fonts for.
const GOOGLE_FONTS: &str = "https://fonts.googleapis.com/css2";

/// The font file, relative to this crate's `examples` directory.
const FONT: &str = "assets/Inter-Regular.ttf";

/// The weights the pages ask Google Fonts for. The repository keeps one file, so every
/// weight is the same face and the browser picks it the way it would pick a static one.
const WEIGHTS: [u16; 4] = [400, 500, 600, 800];

/// Serves the lab's font, and nothing else.
#[derive(Debug, Clone)]
pub struct LabFonts {
    font: PathBuf,
}

impl LabFonts {
    /// The loader for the font in `examples`, which holds this crate's `examples` directory.
    pub fn new(examples: impl AsRef<Path>) -> Self {
        Self {
            font: examples.as_ref().join(FONT),
        }
    }

    /// The font file's path.
    #[must_use]
    pub fn font(&self) -> &Path {
        &self.font
    }

    /// The stylesheet the Google Fonts URL is mapped to.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::NotFound`] when the font has not been fetched.
    fn stylesheet(&self) -> Result<Vec<u8>, LoadError> {
        if !self.font.is_file() {
            return Err(LoadError::NotFound {
                url: self.font.display().to_string(),
            });
        }
        let src = format!("file://{}", self.font.display());
        let mut css = String::new();
        for weight in WEIGHTS {
            let _ = writeln!(
                css,
                "@font-face{{font-family:'Inter';font-style:normal;font-weight:{weight};src:url('{src}') format('truetype');}}"
            );
        }
        Ok(css.into_bytes())
    }
}

impl ResourceLoader for LabFonts {
    fn load(&self, url: &ResourceUrl, _max_bytes: Option<usize>) -> Result<Vec<u8>, LoadError> {
        if url.as_str().starts_with(GOOGLE_FONTS) {
            return self.stylesheet();
        }
        // The URL of a file names it the way the platform writes a path, so the two are
        // compared as paths: a Windows URL carries its drive letter in the path, and the
        // path of the file has it too.
        if url.scheme() == "file" && url.file_path().as_deref() == Some(self.font.as_path()) {
            return std::fs::read(&self.font).map_err(|_| LoadError::NotFound {
                url: self.font.display().to_string(),
            });
        }
        Err(LoadError::UnsupportedScheme {
            url: url.as_str().to_owned(),
        })
    }
}
