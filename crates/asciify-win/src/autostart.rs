use std::path::Path;

use anyhow::{Context, Result};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_VALUE_NAME: &str = "ASCIIfy";

fn check(status: WIN32_ERROR, context: &str) -> Result<()> {
    if status.0 == 0 {
        Ok(())
    } else {
        Err(windows::core::Error::from(status)).with_context(|| context.to_string())
    }
}

fn open_run_key(access: windows::Win32::System::Registry::REG_SAM_FLAGS) -> Result<HKEY> {
    let subkey: Vec<u16> = RUN_SUBKEY.encode_utf16().chain(Some(0)).collect();
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            access,
            &mut key,
        )
    };
    check(status, "RegOpenKeyExW(HKCU\\...\\Run)")?;
    Ok(key)
}

/// Writes/removes a single Run value. Tests use a unique value name and clean
/// it up; the application uses `AUTOSTART_VALUE_NAME`.
pub fn set_run_entry(value_name: &str, command: Option<&str>) -> Result<()> {
    let key = open_run_key(KEY_SET_VALUE | KEY_QUERY_VALUE)?;
    let name: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let result = match command {
        Some(command) => {
            let data: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
            let bytes =
                unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
            check(
                unsafe { RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) },
                "RegSetValueExW ASCIIfy autostart",
            )
        }
        None => {
            let status = unsafe { RegDeleteValueW(key, PCWSTR(name.as_ptr())) };
            if status == ERROR_FILE_NOT_FOUND || status.0 == 0 {
                Ok(())
            } else {
                check(status, "RegDeleteValueW ASCIIfy autostart")
            }
        }
    };
    let _ = unsafe { RegCloseKey(key) };
    result
}

pub fn query_run_entry(value_name: &str) -> Result<Option<String>> {
    let key = open_run_key(KEY_QUERY_VALUE)?;
    let name: Vec<u16> = value_name.encode_utf16().chain(Some(0)).collect();
    let mut value_type = windows::Win32::System::Registry::REG_VALUE_TYPE::default();
    let mut size = 0u32;
    let first = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut value_type),
            None,
            Some(&mut size),
        )
    };
    if first == ERROR_FILE_NOT_FOUND {
        let _ = unsafe { RegCloseKey(key) };
        return Ok(None);
    }
    if first.0 != 0 {
        let _ = unsafe { RegCloseKey(key) };
        check(first, "RegQueryValueExW ASCIIfy autostart size")?;
    }
    let mut bytes = vec![0u8; size as usize];
    let second = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut value_type),
            Some(bytes.as_mut_ptr()),
            Some(&mut size),
        )
    };
    let _ = unsafe { RegCloseKey(key) };
    check(second, "RegQueryValueExW ASCIIfy autostart value")?;
    if value_type != REG_SZ {
        return Ok(None);
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .take_while(|unit| *unit != 0)
        .collect();
    Ok(Some(String::from_utf16_lossy(&units)))
}

pub fn autostart_command(exe: &Path) -> String {
    format!("\"{}\" --autostart", exe.display())
}

/// Enable/disable login launch for the current user without administrator rights.
pub fn set_autostart(enabled: bool, exe: &Path) -> Result<()> {
    if enabled {
        let command = autostart_command(exe);
        set_run_entry(AUTOSTART_VALUE_NAME, Some(&command))
    } else {
        set_run_entry(AUTOSTART_VALUE_NAME, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_value_roundtrip_with_unique_test_name() {
        let name = format!("ASCIIfy.Test.{}.{}", std::process::id(), 42);
        let _ = set_run_entry(&name, None);
        set_run_entry(&name, Some("\"C:\\Temp\\asciify.exe\" --autostart")).unwrap();
        assert_eq!(
            query_run_entry(&name).unwrap().as_deref(),
            Some("\"C:\\Temp\\asciify.exe\" --autostart")
        );
        set_run_entry(&name, None).unwrap();
        assert_eq!(query_run_entry(&name).unwrap(), None);
        let _ = set_run_entry(&name, None);
    }

    #[test]
    fn command_quotes_windows_path_with_spaces_and_cyrillic() {
        let command = autostart_command(Path::new(r"C:\Users\Дмитрий\ASCIIfy\asciify.exe"));
        assert_eq!(
            command,
            r#""C:\Users\Дмитрий\ASCIIfy\asciify.exe" --autostart"#
        );
    }
}
