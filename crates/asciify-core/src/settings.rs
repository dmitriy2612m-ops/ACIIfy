use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::error::SettingsError;
use crate::profile::Profile;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_HOTKEY: &str = "Ctrl+Alt+Shift+P";

fn default_hotkey() -> String {
    DEFAULT_HOTKEY.to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PauseSettings {
    pub fullscreen: bool,
    pub include_maximized: bool,
    pub resume_delay_ms: u16,
    pub session_lock: bool,
    pub suspend: bool,
    pub display_off: bool,
}

impl Default for PauseSettings {
    fn default() -> Self {
        Self {
            fullscreen: true,
            include_maximized: false,
            resume_delay_ms: 750,
            session_lock: true,
            suspend: true,
            display_off: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub active_profile: Option<String>,
    pub profiles: Vec<Profile>,
    pub autostart: bool,
    pub software_decode: bool,
    pub gif_cache_mib: u16,
    pub pause: PauseSettings,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            active_profile: None,
            profiles: Vec::new(),
            // Selected by the user in the stage-4 UI survey: a new user's
            // default is autostart enabled. Existing saved settings are not
            // rewritten just because this default changed.
            autostart: true,
            software_decode: false,
            gif_cache_mib: 32,
            pause: PauseSettings::default(),
            hotkey: default_hotkey(),
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<(), SettingsError> {
        if self.schema_version != CURRENT_SCHEMA_VERSION {
            return Err(SettingsError::UnsupportedVersion(self.schema_version));
        }
        let mut ids = BTreeSet::new();
        for (index, profile) in self.profiles.iter().enumerate() {
            profile
                .validate()
                .map_err(|source| SettingsError::InvalidProfile { index, source })?;
            if !ids.insert(profile.id.as_str()) {
                return Err(SettingsError::DuplicateProfile(profile.id.clone()));
            }
        }
        if let Some(active) = &self.active_profile
            && !ids.contains(active.as_str())
        {
            return Err(SettingsError::UnknownActiveProfile(active.clone()));
        }
        Ok(())
    }

    pub fn to_toml_string(&self) -> Result<String, SettingsError> {
        toml::to_string(self).map_err(|error| SettingsError::Serialize(error.to_string()))
    }

    pub fn from_toml_str(text: &str) -> Result<Self, SettingsError> {
        let settings: Self =
            toml::from_str(text).map_err(|error| SettingsError::Parse(error.to_string()))?;
        settings.validate()?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::AsciiStyle;

    fn profile(id: &str) -> Profile {
        Profile {
            id: id.into(),
            name: "Test".into(),
            source: "sample.mp4".into(),
            style: AsciiStyle::default(),
            target_fps: 30,
        }
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let settings = AppSettings {
            active_profile: Some("night".into()),
            profiles: vec![profile("night")],
            ..AppSettings::default()
        };
        let text = settings.to_toml_string().unwrap();
        let loaded = AppSettings::from_toml_str(&text).unwrap();
        assert_eq!(loaded, settings);
        assert!(loaded.pause.fullscreen);
        assert!(loaded.autostart);
        assert_eq!(loaded.hotkey, DEFAULT_HOTKEY);
    }

    #[test]
    fn active_profile_must_exist_and_ids_must_be_unique() {
        let mut settings = AppSettings {
            active_profile: Some("missing".into()),
            ..AppSettings::default()
        };
        assert!(matches!(
            settings.validate(),
            Err(SettingsError::UnknownActiveProfile(_))
        ));
        settings.active_profile = Some("a".into());
        settings.profiles = vec![profile("a"), profile("a")];
        assert!(matches!(
            settings.validate(),
            Err(SettingsError::DuplicateProfile(_))
        ));
    }
}
