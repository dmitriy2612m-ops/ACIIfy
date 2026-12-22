//! Native resizing, caption controls and system menu belong to Windows.
use eframe::egui::{Vec2, vec2};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM},
    Graphics::Dwm::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
        WindowsAndMessaging::*,
    },
};

pub(super) fn initial_size() -> Vec2 {
    let _ = asciify_win::enable_dpi_awareness();
    let preferred = vec2(1280., 790.);
    let mut work = RECT::default();
    // SAFETY: SPI_GETWORKAREA writes a single RECT on the calling thread.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            Default::default(),
        )
        .is_err()
        {
            return preferred;
        }
        let scale = GetDpiForSystem().max(96) as f32 / 96.;
        let available = vec2(
            (work.right - work.left) as f32,
            (work.bottom - work.top) as f32,
        ) / scale;
        preferred.min((available - vec2(40., 84.)).max(vec2(680., 420.)))
    }
}

pub(super) fn configure(cc: &eframe::CreationContext<'_>) {
    let Ok(handle) = cc.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(window) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(window.hwnd.get() as _);
    // COLORREF is 0x00BBGGRR. Older Windows versions ignore unsupported colors.
    for (attr, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, 1_u32),
        (DWMWA_CAPTION_COLOR, 0x00252222),
        (DWMWA_BORDER_COLOR, 0x00383434),
        (DWMWA_TEXT_COLOR, 0x00f7f5f5),
    ] {
        // SAFETY: the creation context owns this HWND, each attribute is a DWORD.
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, attr, (&raw const value).cast(), 4);
        }
    }

    // Target the real main window even during hidden autostart, when the
    // currently active HWND can belong to the tray. Resource 1 is app.rc.
    // SAFETY: LR_SHARED keeps the handles valid for the module lifetime.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        let dpi = GetDpiForWindow(hwnd);
        for (kind, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let px = GetSystemMetricsForDpi(metric, dpi);
            let name = windows::core::PCWSTR(std::ptr::without_provenance(1));
            if let Ok(icon) = LoadImageW(
                Some(HINSTANCE(module.0)),
                name,
                IMAGE_ICON,
                px,
                px,
                LR_SHARED,
            ) {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(kind as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
    }
}
