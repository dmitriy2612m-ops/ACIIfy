use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ASCIIFY_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("ASCIIfy");
    }
    PathBuf::from(".").join("ASCIIfy")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.toml")
}

pub fn log_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("ASCIIFY_LOG_DIR") {
        return PathBuf::from(dir);
    }
    if std::env::var_os("ASCIIFY_DATA_DIR").is_some() {
        return data_dir().join("logs");
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("ASCIIfy").join("logs");
    }
    data_dir().join("logs")
}

pub fn log_path() -> PathBuf {
    log_dir().join("asciify.log")
}

pub fn init() {
    let path = log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = LOG_FILE.set(Mutex::new(file));
    }
}

pub fn log(message: impl AsRef<str>) {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let line = format!("[{millis}] {}\n", message.as_ref());
    if let Some(file) = LOG_FILE.get()
        && let Ok(mut file) = file.lock()
    {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    } else if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Stdout/stderr handles for worker processes. Both share the same append-only
/// file so crashes and panics remain inspectable from the GUI build.
pub fn worker_stdio() -> Option<(File, File)> {
    let stdout = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
        .ok()?;
    let stderr = stdout.try_clone().ok()?;
    Some((stdout, stderr))
}
