//! Bounded streaming media decoders. Every decoder writes into a caller-owned
//! RGBA buffer, so steady-state playback does not allocate a frame per tick.

mod gif_source;
mod image_source;
mod mp4;
mod video_mf;

pub use mp4::Mp4Writer;

use std::path::Path;

use anyhow::{Context, Result, bail};

use gif_source::GifSource;
use image_source::ImageSource;
use video_mf::VideoSource;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Image,
    Gif,
    Video,
}

impl SourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            SourceKind::Image => "image",
            SourceKind::Gif => "gif",
            SourceKind::Video => "h264-mf",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameMeta {
    pub width: u32,
    pub height: u32,
    /// Presentation timestamp relative to the beginning of the current loop.
    pub pts_ms: u64,
    /// Duration of this frame in the source timeline. Static images use 0.
    pub duration_ms: u32,
}

pub struct MediaSource {
    inner: Source,
}

enum Source {
    Image(ImageSource),
    Gif(Box<GifSource>),
    Video(Box<VideoSource>),
}

impl MediaSource {
    /// Open a local JPG, PNG, WebP, GIF or MP4 file. The format is selected by
    /// extension; unsupported containers fail before any wallpaper window is
    /// created.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with_decoder(path, false)
    }

    pub fn open_with_decoder(path: &Path, software_only: bool) -> Result<Self> {
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let inner = match extension.as_str() {
            "jpg" | "jpeg" | "png" | "webp" => Source::Image(
                ImageSource::open(path)
                    .with_context(|| format!("could not open image {}", path.display()))?,
            ),
            "gif" => {
                Source::Gif(Box::new(GifSource::open(path).with_context(|| {
                    format!("could not open GIF {}", path.display())
                })?))
            }
            "mp4" | "m4v" | "mov" => Source::Video(Box::new(
                VideoSource::open(path, software_only)
                    .with_context(|| format!("could not open video {}", path.display()))?,
            )),
            _ => bail!(
                "unsupported media extension '.{extension}' for {}; supported: JPG, PNG, WebP, GIF, MP4 (H.264)",
                path.display()
            ),
        };
        Ok(Self { inner })
    }

    pub fn kind(&self) -> SourceKind {
        match &self.inner {
            Source::Image(_) => SourceKind::Image,
            Source::Gif(_) => SourceKind::Gif,
            Source::Video(_) => SourceKind::Video,
        }
    }

    pub fn is_static(&self) -> bool {
        matches!(self.inner, Source::Image(_))
    }

    /// Whether a video is being decoded through the DXVA/D3D11 hardware path.
    /// Returns `None` for non-video sources and `Some(false)` for the software
    /// NV12/RGB32 fallbacks.
    pub fn hardware_video_decoding(&self) -> Option<bool> {
        match &self.inner {
            Source::Video(source) => Some(source.hardware()),
            _ => None,
        }
    }

    /// Decode the next frame into `out` as top-down RGBA8. Returns `None` at
    /// the end of the current pass; the worker keeps the previous frame on
    /// screen while it handles the boundary and restarts the source.
    pub fn decode_into(&mut self, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        match &mut self.inner {
            Source::Image(source) => source.decode_into(out),
            Source::Gif(source) => source.decode_into(out),
            Source::Video(source) => source.decode_into(out),
        }
    }

    /// Rewind to the first frame of the next pass. Video reuses its Source
    /// Reader and seeks to zero; GIF reopens the decoder; images re-arm their
    /// single decoded frame.
    pub fn restart(&mut self) -> Result<()> {
        match &mut self.inner {
            Source::Image(source) => {
                source.restart();
                Ok(())
            }
            Source::Gif(source) => source.restart(),
            Source::Video(source) => source.restart(),
        }
    }

    /// Restore a decoder to the first frame at or after `pts_ms` within the
    /// current source pass. It is used after a pause freed the decoder: video
    /// seeks to a keyframe and decodes forward; GIF replays composition up to
    /// the requested frame. The returned frame is already decoded into `out`.
    /// Callers normally invoke this on a freshly opened `MediaSource`.
    pub fn seek_into(&mut self, pts_ms: u64, out: &mut Vec<u8>) -> Result<Option<FrameMeta>> {
        match &mut self.inner {
            Source::Image(source) => {
                if pts_ms != 0 {
                    return Ok(None);
                }
                source.decode_into(out)
            }
            Source::Gif(source) => source.seek_into(pts_ms, out),
            Source::Video(source) => source.seek_into(pts_ms, out),
        }
    }
}
