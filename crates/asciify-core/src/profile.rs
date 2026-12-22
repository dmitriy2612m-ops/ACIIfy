use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::error::ProfileError;
use crate::style::{AsciiStyle, DEFAULT_FPS, MAX_FPS, MIN_FPS};

fn default_fps() -> u16 {
    DEFAULT_FPS
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub source: PathBuf,
    #[serde(default)]
    pub style: AsciiStyle,
    #[serde(default = "default_fps")]
    pub target_fps: u16,
}

impl Profile {
    pub fn validate(&self) -> Result<(), ProfileError> {
        if self.id.trim().is_empty() {
            return Err(ProfileError::EmptyId);
        }
        if self.name.trim().is_empty() {
            return Err(ProfileError::EmptyName);
        }
        if self.source.as_os_str().is_empty() {
            return Err(ProfileError::EmptySource);
        }
        if !(MIN_FPS..=MAX_FPS).contains(&self.target_fps) {
            return Err(ProfileError::FpsOutOfRange {
                actual: self.target_fps,
                min: MIN_FPS,
                max: MAX_FPS,
            });
        }
        self.style.validate()?;
        Ok(())
    }
}
