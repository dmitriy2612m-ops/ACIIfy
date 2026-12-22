use serde::{Deserialize, Serialize};

use crate::error::StyleError;

pub const DEFAULT_COLUMNS: u16 = 160;
pub const DEFAULT_FPS: u16 = 30;
pub const MIN_COLUMNS: u16 = 16;
pub const MAX_COLUMNS: u16 = 400;
pub const MIN_FPS: u16 = 1;
pub const MAX_FPS: u16 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    Fill,
    Fit,
    #[default]
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GlyphSet {
    #[default]
    Ascii,
    Blocks,
    Braille,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorMode {
    /// Preserve the colours averaged from the source frame.
    #[default]
    Original,
    /// Paint every glyph with `foreground`.
    Monochrome,
    /// Blend each source colour toward `foreground` by `tint_strength`.
    Tint,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AsciiStyle {
    pub glyph_set: GlyphSet,
    pub symbols: crate::SymbolSettings,
    pub interaction: crate::interaction::InteractionSettings,
    pub columns: u16,
    pub zoom: u16,
    pub offset_x: i16,
    pub offset_y: i16,
    pub fit: FitMode,
    /// 1.0 leaves luminance unchanged; values above 1 increase contrast.
    pub contrast: f32,
    /// Luminance is raised to this power before choosing a glyph. 0.5 is the
    /// sqrt-like curve used by the stage 1 prototype and brightens mid-tones.
    pub gamma: f32,
    pub color_mode: ColorMode,
    #[serde(with = "rgb_serde")]
    pub foreground: [u8; 3],
    pub tint_strength: f32,
    #[serde(with = "rgb_serde")]
    pub background: [u8; 3],
}

impl Default for AsciiStyle {
    fn default() -> Self {
        Self {
            glyph_set: GlyphSet::Ascii,
            symbols: Default::default(),
            interaction: Default::default(),
            columns: DEFAULT_COLUMNS,
            zoom: 100,
            offset_x: 0,
            offset_y: 0,
            fit: FitMode::Stretch,
            contrast: 1.0,
            gamma: 0.55,
            color_mode: ColorMode::Original,
            foreground: [255, 255, 255],
            tint_strength: 0.65,
            background: [0, 0, 0],
        }
    }
}

impl AsciiStyle {
    pub fn validate(&self) -> Result<(), StyleError> {
        self.symbols.validate()?;
        if !(25..=400).contains(&self.zoom)
            || !(-100..=100).contains(&self.offset_x)
            || !(-100..=100).contains(&self.offset_y)
        {
            return Err(StyleError::InvalidFraming);
        }
        if !(MIN_COLUMNS..=MAX_COLUMNS).contains(&self.columns) {
            return Err(StyleError::ColumnsOutOfRange {
                actual: self.columns,
                min: MIN_COLUMNS,
                max: MAX_COLUMNS,
            });
        }
        if !self.contrast.is_finite() || !(0.25..=3.0).contains(&self.contrast) {
            return Err(StyleError::ContrastOutOfRange {
                actual: self.contrast,
                min: 0.25,
                max: 3.0,
            });
        }
        if !self.gamma.is_finite() || !(0.2..=2.0).contains(&self.gamma) {
            return Err(StyleError::GammaOutOfRange {
                actual: self.gamma,
                min: 0.2,
                max: 2.0,
            });
        }
        if !self.tint_strength.is_finite() || !(0.0..=1.0).contains(&self.tint_strength) {
            return Err(StyleError::TintStrengthOutOfRange(self.tint_strength));
        }
        Ok(())
    }
}

/// `#RRGGBB` in TOML, compact and readable for profiles.
mod rgb_serde {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    pub fn serialize<S: Serializer>(rgb: &[u8; 3], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 3], D::Error> {
        let text = String::deserialize(deserializer)?;
        parse_hex_rgb(&text).map_err(D::Error::custom)
    }

    fn parse_hex_rgb(text: &str) -> Result<[u8; 3], String> {
        let hex = text
            .strip_prefix('#')
            .ok_or_else(|| format!("colour '{text}' must start with # and use #RRGGBB"))?;
        if hex.len() != 6 {
            return Err(format!("colour '{text}' must use #RRGGBB"));
        }
        let value = u32::from_str_radix(hex, 16)
            .map_err(|_| format!("colour '{text}' is not valid hexadecimal"))?;
        Ok([
            ((value >> 16) & 0xFF) as u8,
            ((value >> 8) & 0xFF) as u8,
            (value & 0xFF) as u8,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_style_is_black_colored_ascii() {
        let style = AsciiStyle::default();
        assert_eq!(style.glyph_set, GlyphSet::Ascii);
        assert_eq!(style.background, [0, 0, 0]);
        assert_eq!(style.color_mode, ColorMode::Original);
        style.validate().unwrap();
    }

    #[test]
    fn validation_rejects_bad_values() {
        let style = AsciiStyle {
            columns: 4,
            ..AsciiStyle::default()
        };
        assert!(matches!(
            style.validate(),
            Err(StyleError::ColumnsOutOfRange { .. })
        ));
        let style = AsciiStyle {
            contrast: f32::NAN,
            ..AsciiStyle::default()
        };
        assert!(matches!(
            style.validate(),
            Err(StyleError::ContrastOutOfRange { .. })
        ));
    }

    #[test]
    fn toml_colour_roundtrip() {
        let style = AsciiStyle {
            background: [0x12, 0x34, 0x56],
            foreground: [0xAB, 0xCD, 0xEF],
            ..AsciiStyle::default()
        };
        let text = toml::to_string(&style).unwrap();
        assert!(text.contains("#123456"));
        let back: AsciiStyle = toml::from_str(&text).unwrap();
        assert_eq!(back, style);
    }
}
