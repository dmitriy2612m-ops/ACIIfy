//! GPU rendering of an `AsciiFrame` to a Win32 child window or an offscreen
//! snapshot. The glyph atlas is built once per style/layout.

mod atlas;
mod fonts;
pub use fonts::installed_fonts;
mod renderer;

pub use atlas::GridLayout;
pub use renderer::{AsciiRenderer, PresentOutcome};
pub use wgpu::TextureFormat;
