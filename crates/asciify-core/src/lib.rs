//! Pure ASCIIfy domain model. This crate deliberately has no Windows, GPU or
//! media-decoder dependencies so it can be tested quickly and deterministically.

pub mod clock;
pub mod convert;
pub mod error;
pub mod glyph_set;
pub mod interaction;
pub mod playback;
pub mod profile;
pub mod settings;
pub mod style;
pub mod symbols;
pub use symbols::{Ramp, SymbolSettings};

pub use clock::PlaybackClock;
pub use convert::{AsciiCell, AsciiFrame, convert_for_display, convert_rgba};
pub use error::{ConvertError, ProfileError, SettingsError, StyleError};
pub use glyph_set::{ASCII_RAMP, BLOCK_GLYPHS, glyph_chars, glyph_count, glyph_index_to_char};
pub use playback::{HoldReason, HoldSet, Playback};
pub use profile::Profile;
pub use settings::{AppSettings, CURRENT_SCHEMA_VERSION, DEFAULT_HOTKEY, PauseSettings};
pub use style::{AsciiStyle, ColorMode, FitMode, GlyphSet, MAX_FPS, MIN_FPS};
