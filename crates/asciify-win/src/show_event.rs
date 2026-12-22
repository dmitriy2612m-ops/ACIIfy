use anyhow::{Context, Result};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, SYNCHRONIZATION_ACCESS_RIGHTS, SetEvent, WaitForSingleObject,
};
use windows::core::PCWSTR;

const SHOW_EVENT_NAME: &str = r"Local\ASCIIfy.ShowWindow.v1";
const EVENT_MODIFY_STATE: SYNCHRONIZATION_ACCESS_RIGHTS = SYNCHRONIZATION_ACCESS_RIGHTS(0x0002);

/// Named auto-reset event owned by the GUI controller. A second launch calls
/// `signal_show_event`, then exits; the first instance receives the signal and
/// shows its existing window.
pub struct ShowEvent {
    handle: HANDLE,
}

impl ShowEvent {
    pub fn create() -> Result<Self> {
        let name: Vec<u16> = SHOW_EVENT_NAME.encode_utf16().chain(Some(0)).collect();
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) }
            .context("CreateEventW(ASCIIfy.ShowWindow) failed")?;
        Ok(Self { handle })
    }

    pub fn was_signaled(&self) -> bool {
        let result = unsafe { WaitForSingleObject(self.handle, 0) };
        result == WAIT_OBJECT_0
    }
}

impl Drop for ShowEvent {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// Returns true if an existing GUI instance was signalled to show its window.
pub fn signal_show_event() -> bool {
    let name: Vec<u16> = SHOW_EVENT_NAME.encode_utf16().chain(Some(0)).collect();
    let Ok(handle) = (unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(name.as_ptr())) })
    else {
        return false;
    };
    let result = unsafe { SetEvent(handle) }.is_ok();
    let _ = unsafe { CloseHandle(handle) };
    result
}
