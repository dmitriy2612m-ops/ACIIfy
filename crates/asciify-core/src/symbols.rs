use crate::StyleError;
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ramp {
    #[default]
    Classic,
    Detailed,
    Binary,
    Minimal,
    Matrix,
    Shades,
    Geometric,
    Dots,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SymbolSettings {
    pub ramp: Ramp,
    pub custom: String,
    /// File name in a Windows fonts directory; empty selects the bundled font.
    pub font: String,
    pub auto_sort: bool,
    pub bold: bool,
    pub invert: bool,
    pub variation: u8,
    /// Extra horizontal and vertical whitespace in percent.
    pub tracking: u8,
    pub leading: u8,
}

impl Default for SymbolSettings {
    fn default() -> Self {
        Self {
            ramp: Ramp::Classic,
            custom: " .:-=+*#%@".into(),
            font: String::new(),
            auto_sort: true,
            bold: false,
            invert: false,
            variation: 0,
            tracking: 0,
            leading: 0,
        }
    }
}

impl SymbolSettings {
    pub fn chars(&self) -> &str {
        match self.ramp {
            Ramp::Classic => " .:-=+*#%@",
            Ramp::Detailed => r#" .'!^",:;Il|/\()[]{}<>?+~=xcrvunozXYUJCLQ0OZmwqpdbkhao*#MW&8%B@$"#,
            Ramp::Binary => "10",
            Ramp::Minimal => " .:+#",
            Ramp::Matrix => " ･ﾉｲｿﾘｼﾄﾋﾊﾅｱｴｹｵﾒｶｷｽﾏﾇﾀﾖﾓﾈﾎｻﾐ",
            Ramp::Shades => " ░▒▓█",
            Ramp::Geometric => " ○◇□●◆■",
            Ramp::Dots => " ·•●",
            Ramp::Custom => &self.custom,
        }
    }

    pub fn validate(&self) -> Result<(), StyleError> {
        if self.variation > 100
            || self.leading > 100
            || self.tracking > 100
            || self.custom.chars().count() > 128
            || self.custom.chars().any(char::is_control)
            || (self.ramp == Ramp::Custom
                && (self.custom.trim().is_empty() || self.custom.chars().count() < 2))
            || self.font.len() > 1024
            || self.font.contains([':', '/', '\\'])
            || self.font.chars().any(char::is_control)
        {
            return Err(StyleError::InvalidSymbols);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classic_matches_legacy_and_font_names_cannot_escape_directory() {
        let mut settings = SymbolSettings::default();
        assert_eq!(
            settings.chars().chars().collect::<Vec<_>>(),
            crate::ASCII_RAMP
        );
        settings.font = "../test.ttf".into();
        assert!(settings.validate().is_err());
    }
    #[test]
    fn limit_counts_characters_not_bytes() {
        let mut settings = SymbolSettings {
            ramp: Ramp::Custom,
            custom: "●".repeat(128),
            ..Default::default()
        };
        settings.validate().unwrap();
        settings.custom.push('я');
        assert!(settings.validate().is_err());
    }
}
