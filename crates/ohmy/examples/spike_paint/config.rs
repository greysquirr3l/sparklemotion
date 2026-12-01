//! Command line options.

use std::path::PathBuf;

use super::error::SpikeError;

/// What the run paints and measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// Every primitive in one window, for the screenshot and the feature table.
    Gallery,
    /// Raster layer, new `RenderImage` per frame, never dropped.
    RasterLeak,
    /// Raster layer, new `RenderImage` per frame, previous one dropped.
    RasterEvict,
    /// Raster layer, one `RenderImage` repainted (does not animate).
    RasterStatic,
    /// NV12 `CVPixelBuffer` through `Window::paint_surface`.
    Surface,
}

impl Mode {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::RasterLeak => "leak",
            Self::RasterEvict => "evict",
            Self::RasterStatic => "static",
            Self::Surface => "surface",
        }
    }

    fn parse(name: &str) -> Result<Self, SpikeError> {
        Ok(match name {
            "gallery" => Self::Gallery,
            "leak" => Self::RasterLeak,
            "evict" => Self::RasterEvict,
            "static" => Self::RasterStatic,
            "surface" => Self::Surface,
            other => {
                return Err(SpikeError(format!(
                    "unknown mode {other:?}; use gallery, leak, evict, static or surface"
                )));
            }
        })
    }
}

/// Parsed command line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Config {
    pub(super) mode: Mode,
    /// The run ends after this many seconds of painting.
    pub(super) seconds: f32,
}

impl Config {
    /// Reads `--mode <name>`, `--seconds <n>` and `--font <path>` from the process
    /// arguments. The font path is returned beside the config.
    pub(super) fn from_args() -> Result<(Self, Option<PathBuf>), SpikeError> {
        let mut font = None;
        let mut config = Self {
            mode: Mode::Gallery,
            seconds: 10.0,
        };
        let mut args = std::env::args().skip(1);
        while let Some(flag) = args.next() {
            let value = args
                .next()
                .ok_or_else(|| SpikeError(format!("{flag} needs a value")))?;
            match flag.as_str() {
                "--font" => font = Some(PathBuf::from(value)),
                "--mode" => config.mode = Mode::parse(&value)?,
                "--seconds" => {
                    config.seconds = value
                        .parse()
                        .map_err(|_| SpikeError(format!("bad --seconds value {value:?}")))?;
                }
                other => return Err(SpikeError(format!("unknown flag {other:?}"))),
            }
        }
        Ok((config, font))
    }
}
