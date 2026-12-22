//! Fullscreen classification of the current foreground window.
//!
//! Use visible DWM bounds, tolerating slight frame rounding, plus a Shell
//! signal for exclusive Direct3D. A maximized work area is insufficient.

use std::ffi::c_void;
use std::mem::size_of;

use anyhow::{Result, bail};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromWindow,
};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GWL_STYLE, GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, WS_CAPTION,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    fn from_rect(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ForegroundInfo {
    pub hwnd: isize,
    pub class: String,
    pub pid: u32,
    pub window_rect: Option<PixelRect>,
    pub extended_frame_bounds: Option<PixelRect>,
    pub monitor: PixelRect,
    pub fullscreen: bool,
    pub reason: &'static str,
}

fn is_primary_cover(window: PixelRect, monitor: PixelRect) -> bool {
    // Both rectangles are physical pixels under the worker's per-monitor V2 context.
    const EDGE_SLOP: i32 = 2;
    window.left <= monitor.left + EDGE_SLOP
        && window.top <= monitor.top + EDGE_SLOP
        && window.right >= monitor.right - EDGE_SLOP
        && window.bottom >= monitor.bottom - EDGE_SLOP
}

fn primary_monitor_rect() -> Result<(HMONITOR, PixelRect)> {
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        bail!("GetMonitorInfoW failed for the primary monitor");
    }
    Ok((monitor, PixelRect::from_rect(info.rcMonitor)))
}

fn is_shell_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "SHELLDLL_DefView"
            | "SysListView32"
            | "MultitaskingViewFrame"
    )
}

#[derive(Debug, Clone, Copy)]
struct WindowState<'a> {
    class: &'a str,
    own_process: bool,
    maximized_frame: bool,
    pause_maximized: bool,
    visible: bool,
    iconic: bool,
    cloaked: bool,
    visible_rect: Option<PixelRect>,
}

fn classify(
    window: WindowState<'_>,
    monitor: PixelRect,
    exclusive_d3d: impl FnOnce() -> bool,
) -> (bool, &'static str) {
    if is_shell_class(window.class) {
        (false, "shell surface")
    } else if window.own_process {
        (false, "own process")
    } else if !window.visible {
        (false, "window is not visible")
    } else if window.iconic {
        (false, "window is minimized")
    } else if window.cloaked {
        (false, "window is DWM-cloaked")
    } else {
        match window.visible_rect {
            Some(rect) if !window.maximized_frame && is_primary_cover(rect, monitor) => {
                (true, "foreground frame covers primary monitor within 2 px")
            }
            _ if window.pause_maximized => (true, "maximized foreground window on primary monitor"),
            _ if exclusive_d3d() => (
                true,
                "Windows reports exclusive Direct3D fullscreen on primary foreground",
            ),
            Some(_) => (
                false,
                "foreground window does not cover the full primary monitor",
            ),
            None => (false, "could not read window bounds"),
        }
    }
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    if length <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..length as usize])
    }
}

/// Inspects the current foreground window only. A window is fullscreen when it
/// is visible, uncloaked, not minimized, not a known shell surface, belongs to
/// another process, and covers the primary monitor (including the taskbar
/// area) or Windows reports exclusive Direct3D with foreground on primary.
pub fn inspect_foreground() -> Result<ForegroundInfo> {
    let (primary, monitor) = primary_monitor_rect()?;
    let foreground = unsafe { GetForegroundWindow() };
    if foreground.0.is_null() {
        return Ok(ForegroundInfo {
            hwnd: 0,
            class: String::new(),
            pid: 0,
            window_rect: None,
            extended_frame_bounds: None,
            monitor,
            fullscreen: false,
            reason: "no foreground window",
        });
    }
    let root = unsafe { GetAncestor(foreground, GA_ROOT) };
    let hwnd = if root.0.is_null() { foreground } else { root };
    let class = class_name(hwnd);
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    let mut window_rect = RECT::default();
    let window_rect_result = unsafe { GetWindowRect(hwnd, &mut window_rect) }
        .ok()
        .map(|_| PixelRect::from_rect(window_rect));
    let mut extended = RECT::default();
    let extended_result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut extended as *mut RECT as *mut c_void,
            size_of::<RECT>() as u32,
        )
    }
    .ok()
    .map(|_| PixelRect::from_rect(extended));
    let mut cloaked = 0u32;
    let cloaked_result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut c_void,
            size_of::<u32>() as u32,
        )
    };
    let cloaked_flag = cloaked_result.is_ok() && cloaked != 0;
    let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let iconic = unsafe { IsIconic(hwnd).as_bool() };
    // Extended frame bounds are the visible DWM geometry. Window rect is only
    // a fallback when DWM cannot report it (for example for some legacy
    // windows). It can extend beyond the screen for a merely maximized window.
    let visible_rect = extended_result.or(window_rect_result);
    static GUI_PID: std::sync::LazyLock<Option<u32>> =
        std::sync::LazyLock::new(|| std::env::var("ASCIIFY_GUI_PID").ok()?.parse().ok());
    static INCLUDE_MAXIMIZED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("ASCIIFY_INCLUDE_MAXIMIZED").as_deref() == Ok("1")
    });
    // With an auto-hidden taskbar even a normal maximized captioned window
    // can cover all but two pixels. Keep the opt-in independent of edge slop.
    let zoomed = unsafe { IsZoomed(hwnd).as_bool() };
    let maximized_frame =
        zoomed && unsafe { GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 };
    let (fullscreen, reason) = classify(
        WindowState {
            class: &class,
            own_process: pid == std::process::id() || Some(pid) == *GUI_PID,
            maximized_frame,
            pause_maximized: *INCLUDE_MAXIMIZED
                && unsafe { zoomed && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == primary },
            visible,
            iconic,
            cloaked: cloaked_flag,
            visible_rect,
        },
        monitor,
        // Shell state is global. Exclude other displays and never equate a
        // generic busy/presentation state with a fullscreen game.
        || unsafe {
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) == primary
                && SHQueryUserNotificationState().ok() == Some(QUNS_RUNNING_D3D_FULL_SCREEN)
        },
    );
    Ok(ForegroundInfo {
        hwnd: hwnd.0 as isize,
        class,
        pid,
        window_rect: window_rect_result,
        extended_frame_bounds: extended_result,
        monitor,
        fullscreen,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: PixelRect = PixelRect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    #[test]
    fn full_cover_including_taskbar_is_fullscreen() {
        let window = PixelRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(is_primary_cover(window, MONITOR));
    }

    #[test]
    fn tolerates_frame_rounding_but_not_visible_gaps() {
        let rounded = PixelRect {
            left: 2,
            top: 1,
            right: 1919,
            bottom: 1078,
        };
        assert!(is_primary_cover(rounded, MONITOR));
        assert!(!is_primary_cover(
            PixelRect {
                bottom: 1077,
                ..rounded
            },
            MONITOR
        ));
    }

    #[test]
    fn exclusive_d3d_can_override_stale_bounds() {
        let game = WindowState {
            class: "Game",
            own_process: false,
            maximized_frame: false,
            pause_maximized: false,
            visible: true,
            iconic: false,
            cloaked: false,
            visible_rect: Some(PixelRect {
                right: 1280,
                bottom: 720,
                ..MONITOR
            }),
        };
        assert!(!classify(game, MONITOR, || false).0);
        assert!(classify(game, MONITOR, || true).0);
        let captioned = WindowState {
            maximized_frame: true,
            visible_rect: Some(PixelRect {
                bottom: 1078,
                ..MONITOR
            }),
            ..game
        };
        assert!(!classify(captioned, MONITOR, || false).0);
        let maximized = WindowState {
            pause_maximized: true,
            ..captioned
        };
        assert!(classify(maximized, MONITOR, || false).0);
        assert!(
            !classify(
                WindowState {
                    own_process: true,
                    ..maximized
                },
                MONITOR,
                || true
            )
            .0
        );
        assert!(
            classify(
                WindowState {
                    visible_rect: None,
                    ..game
                },
                MONITOR,
                || true
            )
            .0
        );
    }

    #[test]
    fn maximized_work_area_is_not_fullscreen() {
        let maximized_work_area = PixelRect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1032,
        };
        assert!(!is_primary_cover(maximized_work_area, MONITOR));
    }

    #[test]
    fn window_on_secondary_monitor_is_not_primary_fullscreen() {
        let secondary_fullscreen = PixelRect {
            left: 1920,
            top: 0,
            right: 3840,
            bottom: 1080,
        };
        assert!(!is_primary_cover(secondary_fullscreen, MONITOR));
    }

    #[test]
    fn shell_own_minimized_and_cloaked_windows_are_excluded() {
        let full = Some(MONITOR);
        let window = |class, pid, visible, iconic, cloaked, visible_rect| WindowState {
            class,
            own_process: pid == 7,
            maximized_frame: false,
            pause_maximized: false,
            visible,
            iconic,
            cloaked,
            visible_rect,
        };
        let excluded = |candidate| !classify(candidate, MONITOR, || true).0;
        assert!(excluded(window("WorkerW", 42, true, false, false, full)));
        assert!(excluded(window("App", 7, true, false, false, full)));
        assert!(excluded(window("App", 42, false, false, false, full)));
        assert!(excluded(window("App", 42, true, true, false, full)));
        assert!(excluded(window("App", 42, true, false, true, full)));
        assert!(
            !classify(window("App", 42, true, false, false, None), MONITOR, || {
                false
            })
            .0
        );
        let (active, _) = classify(window("App", 42, true, false, false, full), MONITOR, || {
            false
        });
        assert!(active);
    }
}
