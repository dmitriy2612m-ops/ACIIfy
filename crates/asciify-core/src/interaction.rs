use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum CursorMode {
    #[default]
    Off = 0,
    Push = 1,
    Lens = 2,
    Ripple = 3,
    Light = 4,
    Scatter = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum AudioMode {
    #[default]
    Off = 0,
    Pulse = 1,
    Spectrum = 2,
    Bass = 3,
    Equalizer = 4,
    Wave = 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InteractionSettings {
    pub cursor: CursorMode,
    pub radius: u16,
    pub strength: u8,
    pub audio: AudioMode,
    pub sensitivity: u16,
}

impl Default for InteractionSettings {
    fn default() -> Self {
        Self {
            cursor: CursorMode::Off,
            radius: 180,
            strength: 60,
            audio: AudioMode::Off,
            sensitivity: 100,
        }
    }
}

impl InteractionSettings {
    pub fn enabled(&self) -> bool {
        self.cursor != CursorMode::Off || self.audio != AudioMode::Off
    }
}

#[test]
fn legacy_profiles_do_not_enable_interaction() {
    let settings = toml::from_str::<InteractionSettings>("").unwrap();
    assert!(!settings.enabled());
    let settings = InteractionSettings {
        cursor: CursorMode::Lens,
        audio: AudioMode::Bass,
        ..settings
    };
    assert!(settings.enabled());
    assert_eq!(
        settings,
        toml::from_str(&toml::to_string(&settings).unwrap()).unwrap()
    );
}
