use std::time::Duration;

use anyhow::{Context, Result, bail};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, FindWindowW,
    GetSystemMetrics, IsWindow, MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, RegisterClassExW,
    SM_CXSCREEN, SM_CYSCREEN, SMTO_NORMAL, SW_SHOWNOACTIVATE, SendMessageTimeoutW, ShowWindow,
    TranslateMessage, WINDOW_EX_STYLE, WM_DESTROY, WM_ERASEBKGND, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS,
};
use windows::core::{PCWSTR, w};

const HOST_CLASS: PCWSTR = w!("ASCIIfyDesktopHost");
const ERROR_CLASS_ALREADY_EXISTS: i32 = 1410;
const WM_SPAWN_WORKER: u32 = 0x052C;

pub fn enable_dpi_awareness() -> Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            .context("SetProcessDpiAwarenessContext failed")
    }
}

pub fn primary_display_size() -> Result<(u32, u32)> {
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    if width <= 0 || height <= 0 {
        bail!("invalid primary display size {width}x{height}; was enable_dpi_awareness called?");
    }
    Ok((width as u32, height as u32))
}

unsafe extern "system" fn host_window_proc(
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

fn ensure_worker_under_progman() -> Result<(HWND, HWND)> {
    let progman =
        unsafe { FindWindowW(w!("Progman"), None) }.context("Progman window not found")?;
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            progman,
            WM_SPAWN_WORKER,
            WPARAM(0xD),
            LPARAM(0x1),
            SMTO_NORMAL,
            1000,
            Some(&mut result),
        );
    }
    std::thread::sleep(Duration::from_millis(300));
    // On the Windows 11 build tested in stage 1, WorkerW is a child of Progman.
    let worker = unsafe { FindWindowExW(Some(progman), None, w!("WorkerW"), None) }
        .context("WorkerW child of Progman was not created; desktop layer is unavailable")?;
    Ok((progman, worker))
}

/// A `WS_CHILD` window placed in the desktop's `WorkerW` layer. It is created
/// hidden; the worker shows it after the first GPU frame is presented, so the
/// desktop never flashes an empty window.
pub struct DesktopHost {
    _progman: HWND,
    worker: HWND,
    hwnd: HWND,
    width: u32,
    height: u32,
}

impl DesktopHost {
    pub fn attach_primary() -> Result<Self> {
        let (width, height) = primary_display_size()?;
        let (progman, worker) = ensure_worker_under_progman()?;
        let hmodule = unsafe { GetModuleHandleW(None) }.context("GetModuleHandleW failed")?;
        let hinstance = HINSTANCE(hmodule.0);
        let class = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(host_window_proc),
            hInstance: hinstance,
            lpszClassName: HOST_CLASS,
            ..Default::default()
        };
        let atom = unsafe { RegisterClassExW(&class) };
        if atom == 0
            && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_CLASS_ALREADY_EXISTS)
        {
            bail!(
                "RegisterClassExW for desktop host failed: {}",
                std::io::Error::last_os_error()
            );
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                HOST_CLASS,
                w!("ASCIIfy wallpaper layer"),
                WS_CHILD | WS_CLIPSIBLINGS | WS_CLIPCHILDREN,
                0,
                0,
                width as i32,
                height as i32,
                Some(worker),
                None,
                Some(hinstance),
                None,
            )
        }
        .context("could not create the desktop host child window")?;
        Ok(Self {
            _progman: progman,
            worker,
            hwnd,
            width,
            height,
        })
    }

    pub const fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub const fn worker(&self) -> HWND {
        self.worker
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    /// False when Explorer restarted (or the shell recreated its tree), which
    /// destroys our child window. The worker then rebuilds the host and
    /// renderer before presenting the frozen frame again.
    pub fn is_alive(&self) -> bool {
        unsafe {
            IsWindow(Some(self.hwnd)).as_bool()
                && IsWindow(Some(self.worker)).as_bool()
                && IsWindow(Some(self._progman)).as_bool()
        }
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).into() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
