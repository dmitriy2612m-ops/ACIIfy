//! Isolated Windows integration for ASCIIfy: desktop host, fullscreen/session/
//! power watchers and the single-instance mutex. Win32 handle types do not
//! leak into the platform-independent crates.

mod atomic;
mod autostart;
mod desktop;
mod fullscreen;
mod hotkey;
mod show_event;
mod single_instance;
mod watchers;

pub use atomic::atomic_write;
pub use autostart::{
    AUTOSTART_VALUE_NAME, autostart_command, query_run_entry, set_autostart, set_run_entry,
};
pub use desktop::{DesktopHost, enable_dpi_awareness, primary_display_size};
pub use fullscreen::{ForegroundInfo, PixelRect, inspect_foreground};
pub use hotkey::{GlobalHotkey, HotkeySpec, parse_hotkey};
pub use show_event::{ShowEvent, signal_show_event};
pub use single_instance::SingleInstance;
pub use watchers::{SystemEvent, SystemWatchers};
