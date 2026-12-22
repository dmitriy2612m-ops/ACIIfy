//! Win32 event watchers for automatic wallpaper holds.
//!
//! A dedicated thread owns a hidden top-level window. It receives WTS
//! session-lock notifications, power/display notifications, and out-of-context
//! WinEvent callbacks for foreground/minimize/geometry transitions. A 250 ms
//! timer re-evaluates the foreground as a safety net for missed WinEvents.
//! Events are converted into independent hold changes; `HoldSet` in the core
//! decides when all causes have cleared.

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    HPOWERNOTIFY, POWERBROADCAST_SETTING, RegisterPowerSettingNotification,
    UnregisterPowerSettingNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, GetMessageW, KillTimer, MSG, OBJID_WINDOW, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, PostMessageW, PostQuitMessage,
    RegisterClassExW, SetTimer, TranslateMessage, WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_POWERBROADCAST,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_OVERLAPPED, WTS_SESSION_LOCK,
    WTS_SESSION_UNLOCK,
};
use windows::core::{PCWSTR, w};

use crate::fullscreen::{ForegroundInfo, inspect_foreground};

const CLASS_NAME: PCWSTR = w!("ASCIIfySystemWatcher");
const WM_REFRESH_FOREGROUND: u32 = WM_APP + 1;
const TIMER_ID: usize = 1;
const POLL_INTERVAL_MS: u32 = 250;
const RESUME_DELAY: Duration = Duration::from_millis(750);
const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;

static WATCHER_HWND: AtomicIsize = AtomicIsize::new(0);
static REFRESH_QUEUED: AtomicBool = AtomicBool::new(false);

/// Changes emitted by the Windows watcher thread. Every automatic cause is
/// independent: the worker maps each variant to its `HoldReason`.
#[derive(Debug, Clone)]
pub enum SystemEvent {
    FullscreenChanged {
        active: bool,
        info: ForegroundInfo,
    },
    SessionLocked(bool),
    Suspended(bool),
    DisplayOff(bool),
    Ready {
        wts_registered: bool,
        display_registered: bool,
        hooks_registered: usize,
    },
    Warning(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AutoState {
    fullscreen: Option<bool>,
    uncovered_since: Option<Instant>,
    resume_delay: Duration,
    locked: bool,
    suspended: bool,
    display_off: bool,
}

impl AutoState {
    fn new() -> Self {
        Self {
            fullscreen: None,
            uncovered_since: None,
            resume_delay: RESUME_DELAY,
            locked: false,
            suspended: false,
            display_off: false,
        }
    }

    // Pause immediately. A transient foreground loss to an overlay or
    // Alt+Tab must not reopen the decoder just to drop it again.
    fn fullscreen_changed(&mut self, active: bool, now: Instant) -> bool {
        if self.fullscreen == Some(true) && !active {
            let since = *self.uncovered_since.get_or_insert(now);
            if now.duration_since(since) < self.resume_delay {
                return false;
            }
        }
        self.uncovered_since = None;
        if self.fullscreen == Some(active) {
            return false;
        }
        self.fullscreen = Some(active);
        true
    }

    fn session_event(&mut self, wparam: u32) -> Option<SystemEvent> {
        let locked = match wparam {
            WTS_SESSION_LOCK => true,
            WTS_SESSION_UNLOCK => false,
            _ => return None,
        };
        if self.locked == locked {
            return None;
        }
        self.locked = locked;
        Some(SystemEvent::SessionLocked(locked))
    }

    fn suspend_event(&mut self, suspended: bool) -> Option<SystemEvent> {
        if self.suspended == suspended {
            return None;
        }
        self.suspended = suspended;
        Some(SystemEvent::Suspended(suspended))
    }

    fn display_state_event(&mut self, state: u8) -> Option<SystemEvent> {
        let off = match state {
            0 => true,
            1 | 2 => false,
            _ => return None,
        };
        if self.display_off == off {
            return None;
        }
        self.display_off = off;
        Some(SystemEvent::DisplayOff(off))
    }
}

unsafe extern "system" fn watcher_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // Location changes are broadcast for many child objects; only the window
    // rectangle can change whether the foreground window covers the monitor.
    if event == EVENT_OBJECT_LOCATIONCHANGE && id_object != OBJID_WINDOW.0 {
        return;
    }
    let raw = WATCHER_HWND.load(Ordering::Acquire);
    if raw != 0 && !REFRESH_QUEUED.swap(true, Ordering::AcqRel) {
        let hwnd = HWND(raw as *mut c_void);
        if unsafe { PostMessageW(Some(hwnd), WM_REFRESH_FOREGROUND, WPARAM(0), LPARAM(0)) }.is_err()
        {
            REFRESH_QUEUED.store(false, Ordering::Release);
        }
    }
}

struct WatcherStart {
    hwnd: isize,
    thread_id: u32,
}

fn publish_fullscreen(
    sender: &Sender<SystemEvent>,
    state: &mut AutoState,
    trace: &mut Option<(isize, &'static str)>,
) {
    match inspect_foreground() {
        Ok(info) => {
            if let Some(last) = trace
                && *last != (info.hwnd, info.reason)
            {
                *last = (info.hwnd, info.reason);
                println!("[worker] fullscreen probe {info:?}");
            }
            if state.fullscreen_changed(info.fullscreen, Instant::now()) {
                let _ = sender.send(SystemEvent::FullscreenChanged {
                    active: info.fullscreen,
                    info,
                });
            }
        }
        Err(error) => {
            let _ = sender.send(SystemEvent::Warning(format!(
                "fullscreen detector failed: {error:#}"
            )));
        }
    }
}

struct Hooks {
    handles: Vec<HWINEVENTHOOK>,
}

impl Hooks {
    fn install() -> Self {
        let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        let ranges = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
        ];
        let mut handles = Vec::new();
        for (first, last) in ranges {
            let hook =
                unsafe { SetWinEventHook(first, last, None, Some(win_event_proc), 0, 0, flags) };
            if !hook.0.is_null() {
                handles.push(hook);
            }
        }
        Self { handles }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        for hook in self.handles.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

fn watcher_thread(
    sender: Sender<SystemEvent>,
    ready_tx: Sender<std::result::Result<WatcherStart, String>>,
) {
    let startup = (|| -> Result<()> {
        let hmodule = unsafe { GetModuleHandleW(None) }.context("GetModuleHandleW failed")?;
        let hinstance = HINSTANCE(hmodule.0);
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(watcher_window_proc),
            hInstance: hinstance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&class) };
        if atom == 0
            && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS)
        {
            bail!(
                "RegisterClassExW for system watcher failed: {}",
                std::io::Error::last_os_error()
            );
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS_NAME,
                w!("ASCIIfy system watcher (hidden)"),
                WS_OVERLAPPED,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(hinstance),
                None,
            )
        }
        .context("CreateWindowExW failed for system watcher")?;
        WATCHER_HWND.store(hwnd.0 as isize, Ordering::Release);
        let thread_id = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let hwnd_raw = hwnd.0 as isize;
        let _ = ready_tx.send(Ok(WatcherStart {
            hwnd: hwnd_raw,
            thread_id,
        }));

        let mut message = MSG::default();

        let wts_registered =
            unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok();
        let power_notify: Option<HPOWERNOTIFY> = unsafe {
            RegisterPowerSettingNotification(
                HANDLE(hwnd.0),
                &GUID_CONSOLE_DISPLAY_STATE,
                DEVICE_NOTIFY_WINDOW_HANDLE,
            )
        }
        .ok();
        let display_registered = power_notify.is_some();
        let hooks = Hooks::install();
        let timer = unsafe { SetTimer(Some(hwnd), TIMER_ID, POLL_INTERVAL_MS, None) };
        let _ = sender.send(SystemEvent::Ready {
            wts_registered,
            display_registered,
            hooks_registered: hooks.handles.len(),
        });
        if timer == 0 {
            let _ = sender.send(SystemEvent::Warning(
                "SetTimer for fullscreen safety polling failed".into(),
            ));
        }
        let mut state = AutoState::new();
        if let Some(ms) = std::env::var("ASCIIFY_RESUME_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
        {
            state.resume_delay = Duration::from_millis(ms.min(5000));
        }
        if timer == 0 {
            // Without a follow-up poll there may never be another event.
            state.resume_delay = Duration::ZERO;
        }
        let mut trace = std::env::var_os("ASCIIFY_TRACE_FULLSCREEN").map(|_| (0, ""));
        publish_fullscreen(&sender, &mut state, &mut trace);

        loop {
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
            if result.0 == 0 || result.0 == -1 {
                break;
            }
            match message.message {
                WM_REFRESH_FOREGROUND | WM_TIMER => {
                    if message.message == WM_REFRESH_FOREGROUND {
                        REFRESH_QUEUED.store(false, Ordering::Release);
                    }
                    publish_fullscreen(&sender, &mut state, &mut trace);
                }
                WM_WTSSESSION_CHANGE => {
                    if let Some(event) = state.session_event(message.wParam.0 as u32) {
                        let _ = sender.send(event);
                    }
                }
                WM_POWERBROADCAST => {
                    let event = message.wParam.0 as u32;
                    match event {
                        PBT_APMSUSPEND => {
                            if let Some(event) = state.suspend_event(true) {
                                let _ = sender.send(event);
                            }
                        }
                        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                            if let Some(event) = state.suspend_event(false) {
                                let _ = sender.send(event);
                            }
                        }
                        PBT_POWERSETTINGCHANGE => {
                            let setting = message.lParam.0 as *const POWERBROADCAST_SETTING;
                            if !setting.is_null() {
                                let setting = unsafe { &*setting };
                                if setting.DataLength >= 1
                                    && setting.PowerSetting == GUID_CONSOLE_DISPLAY_STATE
                                {
                                    // CONSOLE_DISPLAY_STATE is a DWORD in little-endian
                                    // memory; its low byte is 0=off, 1=on, 2=dimmed.
                                    if let Some(event) = state.display_state_event(setting.Data[0])
                                    {
                                        let _ = sender.send(event);
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }

        drop(hooks);
        REFRESH_QUEUED.store(false, Ordering::Release);
        if let Some(handle) = power_notify {
            let _ = unsafe { UnregisterPowerSettingNotification(handle) };
        }
        if wts_registered {
            let _ = unsafe { WTSUnRegisterSessionNotification(hwnd) };
        }
        if timer != 0 {
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_ID) };
        }
        let _ = unsafe { DestroyWindow(hwnd) };
        WATCHER_HWND.store(0, Ordering::Release);
        Ok(())
    })();

    if let Err(error) = startup {
        let _ = ready_tx.send(Err(format!("{error:#}")));
        // We may have created the window before a later step failed; make
        // sure a partially initialised watcher does not remain registered.
        let raw = WATCHER_HWND.swap(0, Ordering::AcqRel);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        let _ = sender.send(SystemEvent::Warning(
            "system watcher thread stopped during startup".into(),
        ));
    }
}

/// Owns the watcher thread and its hidden message window. Dropping this object
/// posts WM_CLOSE and joins the thread, unregistering every notification.
pub struct SystemWatchers {
    hwnd: isize,
    _thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl SystemWatchers {
    pub fn start() -> Result<(Self, Receiver<SystemEvent>)> {
        let (event_tx, event_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("asciify-system-watchers".into())
            .spawn(move || watcher_thread(event_tx, ready_tx))
            .context("could not spawn system watcher thread")?;
        let start = match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(start)) => start,
            Ok(Err(error)) => {
                let _ = thread.join();
                return Err(anyhow!("system watchers did not start: {error}"));
            }
            Err(RecvTimeoutError::Timeout) => {
                let _ = thread.join();
                bail!("system watcher thread did not become ready within 5 seconds");
            }
            Err(RecvTimeoutError::Disconnected) => {
                let _ = thread.join();
                bail!("system watcher thread exited before reporting readiness");
            }
        };
        Ok((
            Self {
                hwnd: start.hwnd,
                _thread_id: start.thread_id,
                thread: Some(thread),
            },
            event_rx,
        ))
    }
}

impl Drop for SystemWatchers {
    fn drop(&mut self) {
        if self.hwnd != 0 {
            let hwnd = HWND(self.hwnd as *mut c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brief_overlay_does_not_restart_the_decoder() {
        let mut state = AutoState::new();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(state.fullscreen_changed(false, start));
        assert!(state.fullscreen_changed(true, at(1)));
        assert!(!state.fullscreen_changed(false, at(100)));
        assert!(!state.fullscreen_changed(false, at(450)));
        assert!(!state.fullscreen_changed(true, at(500)));
        assert!(!state.fullscreen_changed(false, at(900)));
        assert!(!state.fullscreen_changed(false, at(1649)));
        assert_eq!(state.fullscreen, Some(true));
        assert!(state.fullscreen_changed(false, at(1650)));
        assert!(!state.fullscreen_changed(false, at(1900)));
    }

    #[test]
    fn missing_timer_does_not_leave_a_stuck_pause() {
        let mut state = AutoState::new();
        state.resume_delay = Duration::ZERO;
        assert!(state.fullscreen_changed(true, Instant::now()));
        assert!(state.fullscreen_changed(false, Instant::now()));
    }

    #[test]
    fn session_messages_map_to_one_independent_hold() {
        let mut state = AutoState::new();
        assert!(
            state.session_event(99).is_none(),
            "unrelated WTS events must be ignored"
        );
        assert!(matches!(
            state.session_event(WTS_SESSION_LOCK),
            Some(SystemEvent::SessionLocked(true))
        ));
        assert!(state.session_event(WTS_SESSION_LOCK).is_none());
        assert!(matches!(
            state.session_event(WTS_SESSION_UNLOCK),
            Some(SystemEvent::SessionLocked(false))
        ));
        assert!(!state.suspended);
        assert!(!state.display_off);
    }

    #[test]
    fn display_state_is_off_only_for_zero_and_dimmed_is_on() {
        let mut state = AutoState::new();
        assert!(matches!(
            state.display_state_event(0),
            Some(SystemEvent::DisplayOff(true))
        ));
        assert!(state.display_state_event(0).is_none());
        assert!(matches!(
            state.display_state_event(2),
            Some(SystemEvent::DisplayOff(false))
        ));
        assert!(matches!(
            state.display_state_event(0),
            Some(SystemEvent::DisplayOff(true))
        ));
        assert!(matches!(
            state.display_state_event(1),
            Some(SystemEvent::DisplayOff(false))
        ));
        assert!(state.display_state_event(7).is_none());
    }

    #[test]
    fn suspend_and_resume_are_idempotent_and_independent_of_display() {
        let mut state = AutoState::new();
        let _ = state.display_state_event(0);
        assert!(matches!(
            state.suspend_event(true),
            Some(SystemEvent::Suspended(true))
        ));
        assert!(state.suspend_event(true).is_none());
        assert!(state.display_off, "display hold remains active");
        assert!(matches!(
            state.suspend_event(false),
            Some(SystemEvent::Suspended(false))
        ));
        assert!(state.display_off, "resume must not clear display-off");
    }
}
