use thiserror::Error;

#[derive(Debug, Error, PartialEq)]
pub enum StyleError {
    #[error("Некорректный набор символов, шрифт или интервал")]
    InvalidSymbols,
    #[error("zoom must be in 25..=400 and offsets in -100..=100")]
    InvalidFraming,
    #[error("columns must be in {min}..={max}, got {actual}")]
    ColumnsOutOfRange { actual: u16, min: u16, max: u16 },
    #[error("contrast must be finite and in {min}..={max}, got {actual}")]
    ContrastOutOfRange { actual: f32, min: f32, max: f32 },
    #[error("gamma must be finite and in {min}..={max}, got {actual}")]
    GammaOutOfRange { actual: f32, min: f32, max: f32 },
    #[error("tint strength must be finite and in 0..=1, got {0}")]
    TintStrengthOutOfRange(f32),
}

#[derive(Debug, Error)]
pub enum ProfileError {
    #[error("profile id must not be empty")]
    EmptyId,
    #[error("profile name must not be empty")]
    EmptyName,
    #[error("profile source path must not be empty")]
    EmptySource,
    #[error("target_fps must be in {min}..={max}, got {actual}")]
    FpsOutOfRange { actual: u16, min: u16, max: u16 },
    #[error(transparent)]
    Style(#[from] StyleError),
}

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("TOML parse failed: {0}")]
    Parse(String),
    #[error("TOML serialization failed: {0}")]
    Serialize(String),
    #[error("unsupported schema version {0}")]
    UnsupportedVersion(u32),
    #[error("profile {index}: {source}")]
    InvalidProfile {
        index: usize,
        #[source]
        source: ProfileError,
    },
    #[error("duplicate profile id '{0}'")]
    DuplicateProfile(String),
    #[error("active profile '{0}' does not exist")]
    UnknownActiveProfile(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConvertError {
    #[error("frame dimensions must not be zero")]
    ZeroDimensions,
    #[error("grid must have at least one column and one row")]
    EmptyGrid,
    #[error("RGBA buffer has {actual} bytes, expected at least {expected}")]
    BufferTooSmall { actual: usize, expected: usize },
    #[error(
        "grid mismatch: frame has {cols}x{rows}, renderer requires {expected_cols}x{expected_rows}"
    )]
    GridMismatch {
        cols: u32,
        rows: u32,
        expected_cols: u32,
        expected_rows: u32,
    },
}
