use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;

use anyhow::{Context, Result, ensure};
use asciify_core::{AsciiFrame, Profile, convert_for_display};
use asciify_media::{MediaSource, Mp4Writer, SourceKind};
use asciify_render::GridLayout;

use crate::preview::rasterize_ascii;

pub fn extension(path: &Path) -> &'static str {
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
        .as_str()
    {
        "gif" => "gif",
        "mp4" | "mov" | "m4v" => "mp4",
        _ => "png",
    }
}

#[derive(Default)]
struct Progress {
    frames: AtomicU64,
    cancel: AtomicBool,
}

pub struct Export {
    progress: Arc<Progress>,
    thread: Option<JoinHandle<Result<PathBuf>>>,
}

impl Export {
    pub fn start(profile: Profile, software: bool, path: PathBuf) -> Result<Self> {
        let progress = Arc::new(Progress::default());
        let task = progress.clone();
        let size = asciify_win::primary_display_size()?;
        let thread = std::thread::Builder::new()
            .name("ascii-export".into())
            .spawn(move || {
                encode(&profile, software, &path, size, &task)?;
                Ok(path)
            })?;
        Ok(Self {
            progress,
            thread: Some(thread),
        })
    }

    pub fn frames(&self) -> u64 {
        self.progress.frames.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> Option<Result<PathBuf>> {
        if !self.thread.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.thread
                .take()?
                .join()
                .unwrap_or_else(|_| anyhow::bail!("Сбой экспорта")),
        )
    }
}

impl Drop for Export {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn encode(
    profile: &Profile,
    software: bool,
    path: &Path,
    (mut w, mut h): (u32, u32),
    progress: &Progress,
) -> Result<()> {
    profile.validate()?;
    let ext = extension(&profile.source);
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(ext)),
        "Для этого источника выберите .{ext}"
    );
    if path.try_exists()? {
        ensure!(
            path.canonicalize()? != profile.source.canonicalize()?,
            "Выберите имя, отличное от исходного файла"
        );
    }
    let mut source = MediaSource::open_with_decoder(&profile.source, software)?;
    // Keep an existing destination intact on error or cancellation.
    let temp = tempfile::Builder::new()
        .prefix(".asciify-")
        .suffix(&format!(".{ext}"))
        .tempfile_in(path.parent().context("Укажите папку экспорта")?)?
        .into_temp_path();
    let mut animation = None;
    let mut video = None;
    match source.kind() {
        SourceKind::Image => {}
        SourceKind::Gif => {
            let mut gif = gif::Encoder::new(
                BufWriter::new(File::create(&temp)?),
                w.try_into()?,
                h.try_into()?,
                &[],
            )?;
            gif.set_repeat(gif::Repeat::Infinite)?;
            animation = Some(gif);
        }
        SourceKind::Video => {
            w &= !1;
            h &= !1;
            video = Some(Mp4Writer::new(&temp, w, h, profile.target_fps)?);
        }
    }
    let layout = GridLayout::build(w, h, &profile.style)?;
    let grid = (layout.columns, layout.rows);
    let mut ascii = AsciiFrame::new(grid.0, grid.1);
    let mut pixels = Vec::new();
    while let Some(meta) = source.decode_into(&mut pixels)? {
        ensure!(!progress.cancel.load(Ordering::Relaxed), "Экспорт отменён");
        convert_for_display(
            &pixels,
            (meta.width, meta.height),
            grid,
            (w, h),
            &profile.style,
            &mut ascii,
        )?;
        let mut rgba = rasterize_ascii(&ascii, &layout, &profile.style, w, h);
        if let Some(gif) = &mut animation {
            let mut frame = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut rgba, 20);
            frame.delay = (meta.duration_ms / 10).max(1) as u16;
            gif.write_frame(&frame)?;
        } else if let Some(mp4) = &video {
            let duration = if meta.duration_ms > 0 {
                meta.duration_ms
            } else {
                1000 / u32::from(profile.target_fps)
            };
            mp4.write(&rgba, meta.pts_ms, duration)?;
        } else {
            image::save_buffer_with_format(
                &temp,
                &rgba,
                w,
                h,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            )?;
        }
        progress.frames.fetch_add(1, Ordering::Relaxed);
    }
    ensure!(
        progress.frames.load(Ordering::Relaxed) > 0,
        "Нет кадров для экспорта"
    );
    if let Some(gif) = animation {
        gif.into_inner()?.flush()?;
    }
    if let Some(mp4) = video {
        mp4.finish()?;
    }
    ensure!(!progress.cancel.load(Ordering::Relaxed), "Экспорт отменён");
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Profile {
        Profile {
            id: "export".into(),
            name: "export".into(),
            source: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/asciify-media/tests/fixtures")
                .join(name),
            style: Default::default(),
            target_fps: 25,
        }
    }

    #[test]
    fn exports_photo_and_all_gif_frames_with_delays() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("кадр.png");
        encode(
            &fixture("still.jpg"),
            true,
            &path,
            (320, 240),
            &Progress::default(),
        )?;
        let png = image::open(path)?.into_rgba8();
        assert_eq!(png.dimensions(), (320, 240));
        assert!(png.pixels().any(|p| p[0] > 30));
        let path = dir.path().join("анимация.gif");
        encode(
            &fixture("animated.gif"),
            true,
            &path,
            (320, 240),
            &Progress::default(),
        )?;
        let mut source = MediaSource::open(&path)?;
        let mut pixels = Vec::new();
        let mut delays = vec![];
        let mut first = None;
        while let Some(meta) = source.decode_into(&mut pixels)? {
            delays.push(meta.duration_ms);
            first.get_or_insert_with(|| pixels.clone());
        }
        assert_eq!(delays, [40, 80, 40, 120]);
        assert_ne!(first.as_ref(), Some(&pixels));
        Ok(())
    }

    #[test]
    fn video_export_is_playable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut profile = fixture("still.png");
        profile.source = dir.path().join("source.mp4");
        let writer = Mp4Writer::new(&profile.source, 320, 240, 25)?;
        for i in 0..5 {
            writer.write(
                &[i * 50, 20, 80, 255].repeat(320 * 240),
                u64::from(i) * 40,
                40,
            )?;
        }
        writer.finish()?;
        let output = dir.path().join("видео.mp4");
        encode(&profile, true, &output, (640, 360), &Progress::default())?;
        let mut source = MediaSource::open_with_decoder(&output, true)?;
        let mut pixels = Vec::new();
        for i in 0..5 {
            let meta = source.decode_into(&mut pixels)?.unwrap();
            assert_eq!((meta.width, meta.height, meta.pts_ms), (640, 360, i * 40));
        }
        assert!(source.decode_into(&mut pixels)?.is_none());
        Ok(())
    }

    #[test]
    fn cancellation_and_same_path_leave_files_intact() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut profile = fixture("still.png");
        let path = dir.path().join("source.png");
        std::fs::copy(&profile.source, &path)?;
        let old = std::fs::read(&path)?;
        profile.source = path.clone();
        let progress = Progress::default();
        assert!(encode(&profile, true, &path, (320, 240), &progress).is_err());
        assert_eq!(std::fs::read(&path)?, old);
        progress.cancel.store(true, Ordering::Relaxed);
        assert!(encode(&fixture("still.jpg"), true, &path, (320, 240), &progress).is_err());
        assert_eq!(std::fs::read(&path)?, old);
        assert_eq!(dir.path().read_dir()?.count(), 1);
        Ok(())
    }
}
