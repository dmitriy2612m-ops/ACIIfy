use anyhow::{Context, Result};
use asciify_core::AppSettings;

use crate::logging;

/// Load settings from `%APPDATA%\ASCIIfy\settings.toml` (or the test override).
/// Missing file means a new user -> defaults. A malformed file is preserved as
/// a `.corrupt` copy and the app starts with defaults plus a visible warning.
pub fn load_settings() -> (AppSettings, Option<String>) {
    let path = logging::settings_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (AppSettings::default(), None);
        }
        Err(error) => {
            return (
                AppSettings::default(),
                Some(format!(
                    "Не удалось прочитать настройки {}: {error}. Используются значения по умолчанию.",
                    path.display()
                )),
            );
        }
    };
    match AppSettings::from_toml_str(&text) {
        Ok(settings) => (settings, None),
        Err(error) => {
            let backup = path.with_extension("toml.corrupt");
            let backup_note = match std::fs::copy(&path, &backup) {
                Ok(_) => format!("Старый файл сохранён как {}.", backup.display()),
                Err(copy_error) => {
                    format!("Копию повреждённого файла сохранить не удалось: {copy_error}.")
                }
            };
            let _ = std::fs::remove_file(&path);
            (
                AppSettings::default(),
                Some(format!(
                    "Файл настроек повреждён ({error}). {backup_note} Созданы настройки по умолчанию."
                )),
            )
        }
    }
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    settings
        .validate()
        .context("настройки не прошли проверку")?;
    let text = settings
        .to_toml_string()
        .context("не удалось сериализовать настройки")?;
    let path = logging::settings_path();
    asciify_win::atomic_write(&path, text.as_bytes())
        .with_context(|| format!("не удалось сохранить настройки в {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn new_user_defaults_are_saved_and_loaded_atomically() {
        let _guard = LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("asciify-storage-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        // SAFETY: this unit test guards the environment override with LOCK.
        unsafe {
            std::env::set_var("ASCIIFY_DATA_DIR", &dir);
        }
        let (defaults, warning) = load_settings();
        assert!(warning.is_none());
        assert!(defaults.profiles.is_empty());
        assert!(defaults.autostart);
        assert_eq!(defaults.hotkey, "Ctrl+Alt+Shift+P");
        save_settings(&defaults).unwrap();
        let (loaded, warning) = load_settings();
        assert!(warning.is_none());
        assert_eq!(loaded, defaults);
        assert!(logging::settings_path().starts_with(&dir));
        unsafe {
            std::env::remove_var("ASCIIFY_DATA_DIR");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
