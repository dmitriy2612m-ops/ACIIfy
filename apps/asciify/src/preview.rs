use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::gif_cache::GifCache;
use anyhow::{Context, Result};
use asciify_core::{AsciiFrame, AsciiStyle, convert_for_display};
use asciify_media::{MediaSource, SourceKind};
use asciify_render::GridLayout;
use eframe::egui;

pub const PREVIEW_WIDTH: u32 = 1280;
pub const PREVIEW_HEIGHT: u32 = 720;
/// The settings window preview is intentionally capped below the wallpaper
/// target rate. It is a UI aid, not the rendered output; capping it at 15 FPS
/// keeps the preview fluid enough while avoiding a full decode/rasterize/egui
/// frame every 33 ms. The wallpaper worker continues at its configured target.
pub const PREVIEW_MAX_FPS: u16 = 15;

#[derive(Debug, Clone, PartialEq)]
pub struct PreviewConfig {
    pub cache_mib: u16,
    pub software_decode: bool,
    pub source: PathBuf,
    pub style: AsciiStyle,
    pub fps: u16,
}

#[derive(Debug)]
pub struct PreviewFrame {
    pub source_size: (u32, u32),
    pub generation: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug)]
pub enum PreviewEvent {
    Frame(PreviewFrame),
    Error { generation: u64, message: String },
}

enum PreviewCommand {
    Set {
        generation: u64,
        config: PreviewConfig,
    },
    Stop,
}

enum Step {
    Frame {
        rgba: Vec<u8>,
        delay: Duration,
        source_size: (u32, u32),
    },
    Restart,
    StaticDone,
}

struct PreviewSession {
    generation: u64,
    config: PreviewConfig,
    source: Option<MediaSource>,
    cache: GifCache,
    layout: GridLayout,
    display: (u32, u32),
    size: (u32, u32),
    rgba: Vec<u8>,
    frame: AsciiFrame,
    static_source: bool,
    static_emitted: bool,
    frame_interval: Duration,
}

fn preview_size((w, h): (u32, u32)) -> (u32, u32) {
    let factor = (PREVIEW_WIDTH as f64 / w as f64).min(PREVIEW_HEIGHT as f64 / h as f64);
    (
        (w as f64 * factor).round().max(1.) as u32,
        (h as f64 * factor).round().max(1.) as u32,
    )
}

impl PreviewSession {
    // Reuse the open decoder and atlas while editing the framing and tone.
    fn configure(slot: &mut Option<Self>, generation: u64, config: PreviewConfig) -> Result<()> {
        if let Some(current) = slot
            && current.config.source == config.source
            && current.config.software_decode == config.software_decode
            && !current.static_source
            && current.source.is_some()
        {
            config.style.validate()?;
            let display = asciify_win::primary_display_size()?;
            let size = preview_size(display);
            if let Some(source) = &current.source {
                current.cache = Self::cache_for(source, &config);
            }
            if current.size != size
                || current.config.style.columns != config.style.columns
                || current.config.style.glyph_set != config.style.glyph_set
                || current.config.style.symbols != config.style.symbols
            {
                current.layout = GridLayout::build(size.0, size.1, &config.style)?;
            }
            current.generation = generation;
            current.display = display;
            current.size = size;
            current.frame_interval = Duration::from_secs_f64(1.0 / config.fps.max(1) as f64);
            current.config = config;
            return Ok(());
        }
        *slot = None;
        *slot = Some(Self::new(generation, config)?);
        Ok(())
    }

    fn cache_for(source: &MediaSource, config: &PreviewConfig) -> GifCache {
        if source.kind() == SourceKind::Gif {
            GifCache::new(config.cache_mib)
        } else {
            GifCache::default()
        }
    }

    fn new(generation: u64, config: PreviewConfig) -> Result<Self> {
        config.style.validate()?;
        let source = MediaSource::open_with_decoder(&config.source, config.software_decode)
            .with_context(|| format!("не удалось открыть {}", config.source.display()))?;
        let static_source = source.is_static();
        let display = asciify_win::primary_display_size()?;
        let size = preview_size(display);
        let layout = GridLayout::build(size.0, size.1, &config.style)
            .context("не удалось построить сетку превью")?;
        let frame = AsciiFrame::new(layout.columns, layout.rows);
        let frame_interval = Duration::from_secs_f64(1.0 / config.fps.max(1) as f64);
        Ok(Self {
            generation,
            cache: Self::cache_for(&source, &config),
            config,
            source: Some(source),
            layout,
            display,
            size,
            rgba: Vec::new(),
            frame,
            static_source,
            static_emitted: false,
            frame_interval,
        })
    }

    fn step(&mut self) -> Result<Step> {
        if self.static_source && self.static_emitted {
            return Ok(Step::StaticDone);
        }
        let meta = if self.cache.ready() {
            let Some(meta) = self.cache.next_meta() else {
                self.cache.rewind();
                return Ok(Step::Restart);
            };
            self.cache.copy_pending(&mut self.frame);
            meta
        } else {
            let source = self.source.as_mut().context("missing preview decoder")?;
            let meta = match source.decode_into(&mut self.rgba)? {
                Some(meta) => meta,
                None if self.static_source => {
                    self.static_emitted = true;
                    return Ok(Step::StaticDone);
                }
                None => {
                    if self.cache.rewind() {
                        self.source = None;
                        self.rgba = Vec::new();
                    } else {
                        source.restart()?;
                    }
                    return Ok(Step::Restart);
                }
            };
            convert_for_display(
                &self.rgba,
                (meta.width, meta.height),
                (self.layout.columns, self.layout.rows),
                self.display,
                &self.config.style,
                &mut self.frame,
            )?;
            self.cache.record(meta, &self.frame);
            meta
        };
        let rgba = rasterize_ascii(
            &self.frame,
            &self.layout,
            &self.config.style,
            self.size.0,
            self.size.1,
        );
        let mut delay = self.frame_interval;
        if !self.static_source {
            delay = delay.max(Duration::from_millis(meta.duration_ms.max(1) as u64));
        }
        if self.static_source {
            self.static_emitted = true;
        }
        Ok(Step::Frame {
            rgba,
            delay,
            source_size: (meta.width, meta.height),
        })
    }
}

/// PreviewService runs a tiny decoder loop on a background thread. `Stop`
/// destroys its MediaSource, decoder buffer and layout, so a hidden settings
/// window does not keep a decoder running or any preview frame buffers alive.
pub struct PreviewService {
    command_tx: Option<Sender<PreviewCommand>>,
    event_rx: Option<Receiver<PreviewEvent>>,
    thread: Option<JoinHandle<()>>,
    generation: u64,
    current: Option<PreviewConfig>,
    enabled: bool,
}

impl PreviewService {
    pub fn new(ctx: egui::Context) -> Self {
        let (command_tx, command_rx) = mpsc::channel();
        // A modal save dialog can stall the UI. Never queue a movie's worth of frames.
        let (event_tx, event_rx) = mpsc::sync_channel(1);
        let thread_ctx = ctx.clone();
        let thread = thread::Builder::new()
            .name("asciify-preview".into())
            .spawn(move || preview_thread(command_rx, event_tx, thread_ctx))
            .ok();
        Self {
            command_tx: Some(command_tx),
            event_rx: Some(event_rx),
            thread,
            generation: 0,
            current: None,
            enabled: false,
        }
    }

    pub fn set_config(&mut self, config: PreviewConfig) {
        if self.current.as_ref() == Some(&config) {
            return;
        }
        self.generation += 1;
        self.current = Some(config.clone());
        self.enabled = true;
        if let Some(command_tx) = &self.command_tx {
            let _ = command_tx.send(PreviewCommand::Set {
                generation: self.generation,
                config,
            });
        }
    }

    pub fn stop(&mut self) {
        if self.enabled || self.current.is_some() {
            self.enabled = false;
            self.current = None;
            self.generation += 1;
            if let Some(command_tx) = &self.command_tx {
                let _ = command_tx.send(PreviewCommand::Stop);
            }
        }
    }

    pub fn poll(&mut self) -> Option<PreviewEvent> {
        while let Ok(event) = self.event_rx.as_ref()?.try_recv() {
            let generation = match &event {
                PreviewEvent::Frame(frame) => frame.generation,
                PreviewEvent::Error { generation, .. } => *generation,
            };
            if self.enabled && generation == self.generation {
                return Some(event);
            }
        }
        None
    }
}

impl Drop for PreviewService {
    fn drop(&mut self) {
        // Release a producer blocked in send before joining the thread.
        drop(self.event_rx.take());
        if let Some(command_tx) = self.command_tx.take() {
            let _ = command_tx.send(PreviewCommand::Stop);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn preview_thread(
    command_rx: Receiver<PreviewCommand>,
    event_tx: mpsc::SyncSender<PreviewEvent>,
    ctx: egui::Context,
) {
    let mut session: Option<PreviewSession> = None;
    let mut next_due: Option<Instant> = None;
    loop {
        let command = match next_due {
            None => match command_rx.recv() {
                Ok(command) => Some(command),
                Err(_) => return,
            },
            Some(due) => {
                match command_rx.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(command) => Some(command),
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => None,
                }
            }
        };
        if let Some(command) = command {
            // Skip superseded slider positions while a frame was rendering.
            // A Stop is a decoder boundary even if the next Set uses the same path.
            let mut latest = command;
            for next in command_rx.try_iter() {
                if matches!(latest, PreviewCommand::Stop) {
                    session = None;
                }
                latest = next;
            }
            match latest {
                PreviewCommand::Set { generation, config } => {
                    if let Err(error) = PreviewSession::configure(&mut session, generation, config)
                    {
                        session = None;
                        let _ = event_tx.send(PreviewEvent::Error {
                            generation,
                            message: format!("{error:#}"),
                        });
                        ctx.request_repaint();
                    }
                }
                PreviewCommand::Stop => session = None,
            }
            next_due = session.as_ref().map(|_| Instant::now());
            continue;
        }

        let Some(current) = session.as_mut() else {
            continue;
        };
        let started = Instant::now();
        match current.step() {
            Ok(Step::Frame {
                rgba,
                delay,
                source_size,
            }) => {
                let _ = event_tx.send(PreviewEvent::Frame(PreviewFrame {
                    source_size,
                    generation: current.generation,
                    width: current.size.0,
                    height: current.size.1,
                    rgba,
                }));
                ctx.request_repaint();
                next_due = Some(started + delay);
            }
            Ok(Step::Restart) => next_due = Some(Instant::now()),
            Ok(Step::StaticDone) => {
                session = None;
                next_due = None;
            }
            Err(error) => {
                let _ = event_tx.send(PreviewEvent::Error {
                    generation: current.generation,
                    message: format!("{error:#}"),
                });
                ctx.request_repaint();
                session = None;
                next_due = None;
            }
        }
    }
}

fn srgb_to_linear(value: u8) -> f32 {
    let channel = value as f32 / 255.0;
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let channel = value.clamp(0.0, 1.0);
    let encoded = if channel <= 0.003_130_8 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Small CPU rasterizer matching the shader's linear glyph/background blend.
/// It consumes the same `AsciiFrame` and the same `GridLayout` atlas that the
/// wallpaper wgpu renderer uses, so the preview needs no separate GPU surface.
pub fn rasterize_ascii(
    frame: &AsciiFrame,
    layout: &GridLayout,
    style: &AsciiStyle,
    width: u32,
    height: u32,
) -> Vec<u8> {
    debug_assert_eq!(frame.cols, layout.columns);
    debug_assert_eq!(frame.rows, layout.rows);
    let width_usize = width as usize;
    let height_usize = height as usize;
    let mut out = vec![0u8; width_usize * height_usize * 4];
    let bg = [
        srgb_to_linear(style.background[0]),
        srgb_to_linear(style.background[1]),
        srgb_to_linear(style.background[2]),
    ];
    static LINEAR: std::sync::LazyLock<[f32; 256]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|i| srgb_to_linear(i as u8)));
    const LUT_SIZE: usize = 4096;
    static ENCODE_LUT: std::sync::LazyLock<[u8; LUT_SIZE]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|index| linear_to_srgb(index as f32 / (LUT_SIZE - 1) as f32))
    });

    let slot_w = layout.atlas_slot[0] as i32;
    let slot_h = layout.atlas_slot[1] as i32;
    let atlas_cols = layout.atlas_columns as usize;
    let atlas_w = layout.atlas_width as usize;
    // Cache every possible channel/coverage pair for the most common background.
    // Quantization matches the general path, including the 12-bit linear LUT.
    static ON_BLACK: std::sync::LazyLock<Vec<u8>> = std::sync::LazyLock::new(|| {
        let mut table = vec![0; 65536];
        for (pair, v) in table.iter_mut().enumerate() {
            let linear = LINEAR[pair & 255] * ((pair >> 8) as f32 / 255.);
            *v = ENCODE_LUT[(linear * (LUT_SIZE - 1) as f32).round() as usize];
        }
        table
    });
    let black = (style.background == [0, 0, 0]).then(|| ON_BLACK.as_slice());
    let linear = &*LINEAR;
    let encoded = &*ENCODE_LUT;
    let bases: Vec<usize> = frame
        .cells
        .iter()
        .map(|cell| {
            let glyph = cell.glyph as usize % layout.glyph_count.max(1) as usize;
            glyph / atlas_cols * slot_h as usize * atlas_w + glyph % atlas_cols * slot_w as usize
        })
        .collect();
    let cell_width = layout.cell_width;
    let cell_height = layout.cell_height;

    let x_map: Vec<(usize, u32)> = (0..width_usize)
        .map(|x| {
            let col = ((x as f32 / cell_width).floor() as usize).min(frame.cols as usize - 1);
            let local = (x as f32 - col as f32 * cell_width) / cell_width;
            (
                col,
                (local * slot_w as f32)
                    .floor()
                    .clamp(0.0, (slot_w - 1) as f32) as u32,
            )
        })
        .collect();
    let y_map: Vec<(usize, u32)> = (0..height_usize)
        .map(|y| {
            let row = ((y as f32 / cell_height).floor() as usize).min(frame.rows as usize - 1);
            let local = (y as f32 - row as f32 * cell_height) / cell_height;
            (
                row,
                (local * slot_h as f32)
                    .floor()
                    .clamp(0.0, (slot_h - 1) as f32) as u32,
            )
        })
        .collect();
    let cols = frame.cols as usize;
    for (y, &(row, slot_y)) in y_map.iter().enumerate() {
        let row_base = row * cols;
        for (x, &(col, slot_x)) in x_map.iter().enumerate() {
            let cell_index = row_base + col;
            let rgb = frame.cells[cell_index].color;
            let index = bases[cell_index] + slot_y as usize * atlas_w + slot_x as usize;
            let mask = layout.atlas_pixels[index];
            let pixel = (y * width_usize + x) * 4;
            if let Some(table) = black {
                let base = usize::from(mask) << 8;
                for channel in 0..3 {
                    out[pixel + channel] = table[base + usize::from(rgb[channel])];
                }
            } else {
                let coverage = f32::from(mask) / 255.;
                for channel in 0..3 {
                    let value = linear[usize::from(rgb[channel])] * coverage
                        + bg[channel] * (1. - coverage);
                    let entry = (value.clamp(0., 1.) * (LUT_SIZE - 1) as f32).round() as usize;
                    out[pixel + channel] = encoded[entry];
                }
            }
            out[pixel + 3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn preview_respects_primary_aspect_ratio() {
        assert_eq!(super::preview_size((1920, 1080)), (1280, 720));
        assert_eq!(super::preview_size((1280, 1024)), (900, 720));
        assert_eq!(super::preview_size((1080, 1920)), (405, 720));
    }
    use super::*;
    use asciify_core::AsciiCell;

    #[test]
    fn cached_preview_releases_decoder_and_resets_on_style_change() -> Result<()> {
        let mut config = PreviewConfig {
            cache_mib: 8,
            source: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../crates/asciify-media/tests/fixtures/animated.gif"),
            style: AsciiStyle::default(),
            software_decode: true,
            fps: 15,
        };
        let mut session = PreviewSession::new(1, config.clone())?;
        let Step::Frame { rgba: first, .. } = session.step()? else {
            anyhow::bail!("missing first frame")
        };
        for _ in 0..32 {
            if matches!(session.step()?, Step::Restart) {
                break;
            }
        }
        assert!(session.cache.ready());
        assert!(session.source.is_none() && session.rgba.capacity() == 0);
        assert!(matches!(session.step()?, Step::Frame {rgba, ..} if rgba == first));
        let mut slot = Some(session);
        config.style.zoom = 180;
        PreviewSession::configure(&mut slot, 2, config)?;
        let mut edited = slot.unwrap();
        assert!(!edited.cache.ready() && edited.source.is_some());
        assert!(matches!(edited.step()?, Step::Frame {rgba, ..} if rgba != first));
        Ok(())
    }

    #[test]
    fn retry_after_missing_gif_reopens_same_path_and_animates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("возврат.gif");
        let mut service = PreviewService::new(egui::Context::default());
        let config = PreviewConfig {
            cache_mib: 1,
            source: path.clone(),
            style: AsciiStyle::default(),
            software_decode: true,
            fps: 15,
        };
        service.set_config(config.clone());
        let timeout = Duration::from_secs(5);
        assert!(matches!(
            service.event_rx.as_ref().unwrap().recv_timeout(timeout)?,
            PreviewEvent::Error { .. }
        ));
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/asciify-media/tests/fixtures/animated.gif");
        std::fs::copy(fixture, &path)?;
        service.stop();
        service.set_config(config);
        let PreviewEvent::Frame(first) =
            service.event_rx.as_ref().unwrap().recv_timeout(timeout)?
        else {
            anyhow::bail!("missing first frame")
        };
        let PreviewEvent::Frame(second) =
            service.event_rx.as_ref().unwrap().recv_timeout(timeout)?
        else {
            anyhow::bail!("missing second frame")
        };
        assert!(first.rgba != second.rgba);
        Ok(())
    }

    #[test]
    fn rasterizer_with_space_glyph_is_exact_background() {
        let style = AsciiStyle {
            columns: 16,
            background: [12, 34, 56],
            ..AsciiStyle::default()
        };
        let layout = GridLayout::build(160, 90, &style).unwrap();
        let frame = AsciiFrame {
            cols: layout.columns,
            rows: layout.rows,
            cells: vec![
                AsciiCell {
                    glyph: 0,
                    color: [200, 100, 50],
                };
                layout.columns as usize * layout.rows as usize
            ],
        };
        let rgba = rasterize_ascii(&frame, &layout, &style, 160, 90);
        assert_eq!(&rgba[0..4], &[12, 34, 56, 255]);
        assert_eq!(rgba.len(), 160 * 90 * 4);
    }
}
