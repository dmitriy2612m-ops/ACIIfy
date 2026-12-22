use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_REMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

const HOTKEY_ID: i32 = 0x4153; // "AS"

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HotkeySpec {
    pub modifiers: u32,
    pub virtual_key: u32,
    pub canonical: String,
}

/// Parses combinations such as `Ctrl+Alt+Shift+P`, `Ctrl+Alt+P`, `Win+F9`.
/// A modifier is required so an accidental bare letter cannot be registered.
pub fn parse_hotkey(text: &str) -> std::result::Result<HotkeySpec, String> {
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut win = false;
    let mut key: Option<(u32, String)> = None;

    for raw_part in text.split('+') {
        let part = raw_part.trim();
        if part.is_empty() {
            return Err("пустая часть сочетания; пример: Ctrl+Alt+Shift+P".into());
        }
        let lower = part.to_ascii_lowercase();
        match lower.as_str() {
            "ctrl" | "control" => ctrl = true,
            "alt" => alt = true,
            "shift" => shift = true,
            "win" | "windows" => win = true,
            _ => {
                if key.is_some() {
                    return Err(format!(
                        "лишняя клавиша «{part}»: нужна одна основная клавиша"
                    ));
                }
                key = Some(parse_main_key(part)?);
            }
        }
    }
    if !(ctrl || alt || shift || win) {
        return Err("нужен хотя бы один модификатор: Ctrl, Alt, Shift или Win".into());
    }
    let (virtual_key, key_name) =
        key.ok_or_else(|| "не указана основная клавиша (например P)".to_string())?;
    let mut modifiers = MOD_NOREPEAT.0;
    let mut names: Vec<&str> = Vec::new();
    if ctrl {
        modifiers |= MOD_CONTROL.0;
        names.push("Ctrl");
    }
    if alt {
        modifiers |= MOD_ALT.0;
        names.push("Alt");
    }
    if shift {
        modifiers |= MOD_SHIFT.0;
        names.push("Shift");
    }
    if win {
        modifiers |= MOD_WIN.0;
        names.push("Win");
    }
    names.push(&key_name);
    Ok(HotkeySpec {
        modifiers,
        virtual_key,
        canonical: names.join("+"),
    })
}

fn parse_main_key(part: &str) -> std::result::Result<(u32, String), String> {
    let upper = part.to_ascii_uppercase();
    if upper.len() == 1 {
        let ch = upper.as_bytes()[0];
        if ch.is_ascii_alphanumeric() {
            return Ok((ch as u32, upper));
        }
    }
    if let Some(number) = upper.strip_prefix('F')
        && let Ok(index) = number.parse::<u32>()
        && (1..=24).contains(&index)
    {
        return Ok((0x70 + index - 1, format!("F{index}")));
    }
    Err(format!(
        "неизвестная клавиша «{part}»; поддерживаются A–Z, 0–9 и F1–F24"
    ))
}

struct HotkeyThread {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl Drop for HotkeyThread {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// A registered system-wide hotkey. The dedicated thread owns a Windows message
/// queue; WM_HOTKEY wakes it and sends a unit event to the controller.
pub struct GlobalHotkey {
    _inner: HotkeyThread,
    pub canonical: String,
}

impl GlobalHotkey {
    pub fn start(spec: &HotkeySpec) -> Result<(Self, Receiver<()>)> {
        let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<u32, String>>();
        let (event_tx, event_rx) = mpsc::channel::<()>();
        let modifiers = spec.modifiers;
        let virtual_key = spec.virtual_key;
        let join = thread::Builder::new()
            .name("asciify-global-hotkey".into())
            .spawn(move || run_hotkey_thread(modifiers, virtual_key, ready_tx, event_tx))
            .map_err(|error| anyhow!("не удалось запустить поток горячей клавиши: {error}"))?;
        match ready_rx.recv_timeout(Duration::from_secs(3)) {
            Ok(Ok(thread_id)) => Ok((
                Self {
                    _inner: HotkeyThread {
                        thread_id,
                        join: Some(join),
                    },
                    canonical: spec.canonical.clone(),
                },
                event_rx,
            )),
            Ok(Err(message)) => {
                let _ = join.join();
                bail!("{message}")
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = join.join();
                bail!("регистрация горячей клавиши не завершилась за 3 с")
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = join.join();
                bail!("поток горячей клавиши завершился до регистрации")
            }
        }
    }
}

fn run_hotkey_thread(
    modifiers: u32,
    virtual_key: u32,
    ready_tx: Sender<std::result::Result<u32, String>>,
    event_tx: Sender<()>,
) {
    unsafe {
        let mut init = MSG::default();
        let _ = PeekMessageW(&mut init, None, 0, 0, PM_REMOVE);
        if let Err(error) =
            RegisterHotKey(None, HOTKEY_ID, HOT_KEY_MODIFIERS(modifiers), virtual_key)
        {
            let _ = ready_tx.send(Err(format!(
                "не удалось зарегистрировать горячую клавишу: {error}"
            )));
            return;
        }
        let thread_id = GetCurrentThreadId();
        let _ = ready_tx.send(Ok(thread_id));
        let mut message = MSG::default();
        loop {
            let result = GetMessageW(&mut message, None, 0, 0);
            if result.0 == 0 || result.0 == -1 {
                break;
            }
            if message.message == WM_HOTKEY
                && message.wParam.0 == HOTKEY_ID as usize
                && event_tx.send(()).is_err()
            {
                break;
            }
        }
        let _ = UnregisterHotKey(None, HOTKEY_ID);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_and_variants_canonically() {
        let spec = parse_hotkey("shift+ctrl+alt+p").unwrap();
        assert_eq!(spec.canonical, "Ctrl+Alt+Shift+P");
        assert_eq!(spec.virtual_key, 'P' as u32);
        assert_ne!(spec.modifiers & MOD_NOREPEAT.0, 0);
        assert_eq!(parse_hotkey("Ctrl+Alt+P").unwrap().canonical, "Ctrl+Alt+P");
        assert_eq!(parse_hotkey("Win+F9").unwrap().canonical, "Win+F9");
        assert_eq!(parse_hotkey("Ctrl+1").unwrap().virtual_key, '1' as u32);
    }

    #[test]
    fn rejects_missing_key_modifier_and_unknown_names() {
        assert!(parse_hotkey("P").is_err());
        assert!(parse_hotkey("Ctrl+Alt").is_err());
        assert!(parse_hotkey("Ctrl+P+Q").is_err());
        assert!(parse_hotkey("Ctrl+F25").is_err());
        assert!(parse_hotkey("Hyper+P").is_err());
    }
}
