use crate::gif_cache::GifCache;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use asciify_core::{
    AsciiFrame, AsciiStyle, ColorMode, GlyphSet, HoldReason, MAX_FPS, MIN_FPS, Playback,
    convert_for_display,
};
use asciify_media::{FrameMeta, MediaSource, SourceKind};
use asciify_render::{AsciiRenderer, PresentOutcome};
use asciify_win::{
    DesktopHost, SystemEvent, SystemWatchers, enable_dpi_awareness, primary_display_size,
};

use crate::ipc::{self, ControlMessage, PROTOCOL_VERSION, WorkerMessage, write_message};

const MAX_ACTIVE_CLOCK_GAP: Duration = Duration::from_millis(1000);
const INTEGRITY_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const LAYER_RETRY_INTERVAL: Duration = Duration::from_millis(500);
const STATUS_PUSH_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
enum Command {
    Pause,
    Resume,
    Toggle,
    Quit,
    Status,
}

enum WorkerEvent {
    Command(Command),
    IpcDisconnected,
    System(SystemEvent),
}

#[derive(Debug)]
struct WorkerOptions {
    source: PathBuf,
    duration: Option<f64>,
    fps: u16,
    gif_cache_mib: u16,
    style: AsciiStyle,
    snapshot: Option<PathBuf>,
    pause_after: Option<f64>,
    pause_for: f64,
    use_stdin: bool,
    auto_pause: bool,
    pause_fullscreen: bool,
    pause_session: bool,
    pause_suspend: bool,
    pause_display: bool,
    simulate_auto: bool,
    simulate_gpu_loss_after: Option<f64>,
    ipc_pipe: Option<String>,
}

fn value_after(args: &[String], index: &mut usize, flag: &str) -> Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .with_context(|| format!("{flag} requires a value"))
}

fn parse_hex_rgb(value: &str, flag: &str) -> Result<[u8; 3]> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() != 6 {
        bail!("{flag} expects #RRGGBB, got '{value}'");
    }
    let parsed = u32::from_str_radix(hex, 16)
        .with_context(|| format!("{flag} expects hexadecimal #RRGGBB, got '{value}'"))?;
    Ok([
        ((parsed >> 16) & 0xFF) as u8,
        ((parsed >> 8) & 0xFF) as u8,
        (parsed & 0xFF) as u8,
    ])
}

fn parse_f64(value: &str, flag: &str) -> Result<f64> {
    let parsed: f64 = value
        .parse()
        .with_context(|| format!("{flag} expects a number, got '{value}'"))?;
    if !parsed.is_finite() {
        bail!("{flag} must be finite");
    }
    Ok(parsed)
}

fn parse_options(args: &[String]) -> Result<WorkerOptions> {
    let mut source: Option<PathBuf> = None;
    let mut duration: Option<f64> = None;
    let mut fps = 30u16;
    let mut gif_cache_mib = 32u16;
    let mut style = AsciiStyle::default();
    let mut snapshot: Option<PathBuf> = None;
    let mut pause_after: Option<f64> = None;
    let mut pause_for = 2.0f64;
    let mut use_stdin = true;
    let mut pause_fullscreen = true;
    let mut pause_session = true;
    let mut pause_suspend = true;
    let mut pause_display = true;
    let mut simulate_auto = false;
    let mut simulate_gpu_loss_after: Option<f64> = None;
    let mut ipc_pipe: Option<String> = None;
    let mut index = 0usize;
    while index < args.len() {
        let flag = args[index].as_str();
        match flag {
            "--source" => source = Some(value_after(args, &mut index, flag)?.into()),
            "--duration" => {
                let value = parse_f64(&value_after(args, &mut index, flag)?, flag)?;
                if value <= 0.0 {
                    bail!("--duration must be greater than zero");
                }
                duration = Some(value);
            }
            "--fps" => {
                let value = value_after(args, &mut index, flag)?;
                fps = value
                    .parse()
                    .with_context(|| format!("--fps expects an integer, got '{value}'"))?;
            }
            "--gif-cache-mib" => {
                gif_cache_mib = value_after(args, &mut index, flag)?
                    .parse()
                    .context("invalid --gif-cache-mib")?;
                if gif_cache_mib > 256 {
                    bail!("--gif-cache-mib must be in 0..=256");
                }
            }
            "--symbols-json" => {
                style.symbols = serde_json::from_str(&value_after(args, &mut index, flag)?)
                    .context("invalid --symbols-json")?;
            }
            "--interaction-json" => {
                style.interaction = serde_json::from_str(&value_after(args, &mut index, flag)?)
                    .context("invalid --interaction-json")?;
            }
            "--columns" => {
                let value = value_after(args, &mut index, flag)?;
                style.columns = value
                    .parse()
                    .with_context(|| format!("--columns expects an integer, got '{value}'"))?;
            }
            "--zoom" => {
                style.zoom = value_after(args, &mut index, flag)?
                    .parse()
                    .context("invalid --zoom")?
            }
            "--offset-x" => {
                style.offset_x = value_after(args, &mut index, flag)?
                    .parse()
                    .context("invalid --offset-x")?
            }
            "--offset-y" => {
                style.offset_y = value_after(args, &mut index, flag)?
                    .parse()
                    .context("invalid --offset-y")?
            }
            "--fit" => {
                style.fit = match value_after(args, &mut index, flag)?.as_str() {
                    "stretch" => asciify_core::FitMode::Stretch,
                    "fit" => asciify_core::FitMode::Fit,
                    "fill" => asciify_core::FitMode::Fill,
                    _ => bail!("--fit must be stretch, fit or fill"),
                }
            }
            "--glyphs" => {
                style.glyph_set = match value_after(args, &mut index, flag)?.as_str() {
                    "ascii" => GlyphSet::Ascii,
                    "blocks" => GlyphSet::Blocks,
                    "braille" => GlyphSet::Braille,
                    other => bail!("--glyphs must be ascii, blocks or braille, got '{other}'"),
                };
            }
            "--color" => {
                style.color_mode = match value_after(args, &mut index, flag)?.as_str() {
                    "original" => ColorMode::Original,
                    "mono" => ColorMode::Monochrome,
                    "tint" => ColorMode::Tint,
                    other => bail!("--color must be original, mono or tint, got '{other}'"),
                };
            }
            "--background" => {
                style.background = parse_hex_rgb(&value_after(args, &mut index, flag)?, flag)?;
            }
            "--foreground" => {
                style.foreground = parse_hex_rgb(&value_after(args, &mut index, flag)?, flag)?;
            }
            "--tint-strength" => {
                style.tint_strength =
                    parse_f64(&value_after(args, &mut index, flag)?, flag)? as f32;
            }
            "--contrast" => {
                style.contrast = parse_f64(&value_after(args, &mut index, flag)?, flag)? as f32;
            }
            "--gamma" => {
                style.gamma = parse_f64(&value_after(args, &mut index, flag)?, flag)? as f32;
            }
            "--snapshot" => snapshot = Some(value_after(args, &mut index, flag)?.into()),
            "--pause-after" => {
                let value = parse_f64(&value_after(args, &mut index, flag)?, flag)?;
                if value < 0.0 {
                    bail!("--pause-after must not be negative");
                }
                pause_after = Some(value);
            }
            "--pause-for" => {
                pause_for = parse_f64(&value_after(args, &mut index, flag)?, flag)?;
                if pause_for < 0.0 {
                    bail!("--pause-for must not be negative");
                }
            }
            "--ipc-pipe" => {
                ipc_pipe = Some(value_after(args, &mut index, flag)?);
            }
            "--no-auto-pause" => {
                pause_fullscreen = false;
                pause_session = false;
                pause_suspend = false;
                pause_display = false;
            }
            "--no-auto-fullscreen" => pause_fullscreen = false,
            "--no-auto-session" => pause_session = false,
            "--no-auto-suspend" => pause_suspend = false,
            "--no-auto-display" => pause_display = false,
            "--simulate-auto" => simulate_auto = true,
            "--simulate-gpu-loss-after" => {
                let value = parse_f64(&value_after(args, &mut index, flag)?, flag)?;
                if value <= 0.0 {
                    bail!("--simulate-gpu-loss-after must be greater than zero");
                }
                simulate_gpu_loss_after = Some(value);
            }
            "--no-stdin" => use_stdin = false,
            "--help" | "-h" => bail!("run 'asciify --help' for usage"),
            other => bail!("unknown worker option '{other}'; run 'asciify --help'"),
        }
        index += 1;
    }
    let source = source.context("--source <file> is required")?;
    let auto_pause = pause_fullscreen || pause_session || pause_suspend || pause_display;
    if !(MIN_FPS..=MAX_FPS).contains(&fps) {
        bail!("--fps must be in {MIN_FPS}..={MAX_FPS}");
    }
    if simulate_auto && !auto_pause {
        bail!("--simulate-auto cannot be combined with --no-auto-pause");
    }
    style.validate()?;
    Ok(WorkerOptions {
        source,
        duration,
        fps,
        gif_cache_mib,
        style,
        snapshot,
        pause_after,
        pause_for,
        use_stdin,
        auto_pause,
        pause_fullscreen,
        pause_session,
        pause_suspend,
        pause_display,
        simulate_auto,
        simulate_gpu_loss_after,
        ipc_pipe,
    })
}

fn spawn_stdin_reader(sender: Sender<WorkerEvent>) {
    thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let command = match line.trim().to_ascii_lowercase().as_str() {
                "pause" | "p" => Some(Command::Pause),
                "resume" | "r" => Some(Command::Resume),
                "toggle" | "t" => Some(Command::Toggle),
                "status" | "s" => Some(Command::Status),
                "quit" | "q" | "exit" => Some(Command::Quit),
                _ => None,
            };
            if let Some(command) = command
                && sender.send(WorkerEvent::Command(command)).is_err()
            {
                break;
            }
        }
    });
}

fn spawn_ipc_reader(file: File, sender: Sender<WorkerEvent>) {
    thread::spawn(move || {
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let line = match line {
                Ok(line) => line,
                Err(error) => {
                    println!("[worker] IPC read ended: {error}");
                    break;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let command = match ipc::parse_control(trimmed) {
                Ok(ControlMessage::Pause) => Command::Pause,
                Ok(ControlMessage::Resume) => Command::Resume,
                Ok(ControlMessage::Toggle) => Command::Toggle,
                Ok(ControlMessage::Shutdown) => Command::Quit,
                Ok(ControlMessage::RequestStatus) => Command::Status,
                Err(error) => {
                    println!("[worker] invalid IPC controller command: {error:#}");
                    continue;
                }
            };
            if sender.send(WorkerEvent::Command(command)).is_err() {
                return;
            }
        }
        let _ = sender.send(WorkerEvent::IpcDisconnected);
    });
}

fn interactive_help() -> &'static str {
    "pause | resume | toggle | status | quit"
}

fn color_hex(rgb: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SimulatedHold {
    at: Instant,
    reason: HoldReason,
    active: bool,
}

/// Synthetic schedule used only by `--simulate-auto`. It exercises the same
/// HoldSet and resource-release path as real notifications, but is explicitly
/// labelled as not being a Windows session/power event.
fn simulated_holds(base: Instant) -> Vec<SimulatedHold> {
    let steps = [
        (800, HoldReason::SessionLocked, true),
        (1600, HoldReason::SessionLocked, false),
        (2400, HoldReason::DisplayOff, true),
        (3200, HoldReason::DisplayOff, false),
        (4000, HoldReason::Suspended, true),
        (4800, HoldReason::Suspended, false),
        (5600, HoldReason::Fullscreen, true),
        (6400, HoldReason::Fullscreen, false),
    ];
    steps
        .into_iter()
        .map(|(ms, reason, active)| SimulatedHold {
            at: base + Duration::from_millis(ms),
            reason,
            active,
        })
        .collect()
}

struct DisplayLayer {
    // Field order is deliberate: the surface/device must be released before
    // the host HWND is destroyed.
    renderer: AsciiRenderer,
    host: DesktopHost,
    cols: u32,
    rows: u32,
    shown: bool,
}

impl DisplayLayer {
    fn new(style: &AsciiStyle) -> Result<Self> {
        let host = DesktopHost::attach_primary()?;
        let renderer = AsciiRenderer::new(host.hwnd(), host.width(), host.height(), style)?;
        let cols = renderer.layout().columns;
        let rows = renderer.layout().rows;
        Ok(Self {
            renderer,
            host,
            cols,
            rows,
            shown: false,
        })
    }

    fn render(&mut self, frame: &AsciiFrame) -> Result<PresentOutcome> {
        let outcome = self.renderer.render(frame)?;
        if outcome == PresentOutcome::Presented && !self.shown {
            self.host.show();
            self.shown = true;
        }
        Ok(outcome)
    }
}

#[derive(Debug, Clone, Copy)]
enum ResumeTarget {
    Pending { pts_ms: u64 },
    AfterLast { pts_ms: u64 },
    Start,
}

fn clamp_active_delta(delta: Duration) -> (Duration, bool) {
    if delta > MAX_ACTIVE_CLOCK_GAP {
        (Duration::ZERO, true)
    } else {
        (delta, false)
    }
}

#[derive(Debug, Clone, Copy)]
struct AutoPauseFlags {
    fullscreen: bool,
    session: bool,
    suspend: bool,
    display: bool,
}

impl AutoPauseFlags {
    fn from_options(options: &WorkerOptions) -> Self {
        Self {
            fullscreen: options.pause_fullscreen,
            session: options.pause_session,
            suspend: options.pause_suspend,
            display: options.pause_display,
        }
    }

    fn allows(self, reason: HoldReason) -> bool {
        match reason {
            HoldReason::Fullscreen => self.fullscreen,
            HoldReason::SessionLocked => self.session,
            HoldReason::Suspended => self.suspend,
            HoldReason::DisplayOff => self.display,
            HoldReason::Manual => true,
        }
    }
}

struct Worker {
    interaction: crate::interaction::Runtime,
    effect_redraws: u64,
    redraw_pending: bool,
    options: WorkerOptions,
    auto_flags: AutoPauseFlags,
    playback: Playback,
    source: Option<MediaSource>,
    cache: GifCache,
    cached_presentations: u64,
    display_size: (u32, u32),
    kind: SourceKind,
    is_static: bool,
    hardware_decode: Option<bool>,
    layer: Option<DisplayLayer>,
    cols: u32,
    rows: u32,
    frame: AsciiFrame,
    last_frame: AsciiFrame,
    have_presented_frame: bool,
    rgba: Vec<u8>,
    pending: Option<FrameMeta>,
    last_meta: Option<FrameMeta>,
    pass_last_presented: Option<FrameMeta>,
    resume_target: Option<ResumeTarget>,
    last_presented_at: Option<Duration>,
    last_presented_meta: Option<FrameMeta>,
    loop_start: Duration,
    loops: u32,
    timeline_started: bool,
    static_rendered: bool,
    snapshot_saved: bool,
    frames_decoded: u64,
    frames_dropped: u64,
    frames_rendered: u64,
    total_decode: Duration,
    total_convert: Duration,
    total_render: Duration,
    manual_pause_count: u32,
    start_wall: Instant,
    last_wall: Instant,
    was_paused: bool,
    paused_transitions: u32,
    restored_transitions: u32,
    clock_gap_suppressed_ms: u64,
    clock_gaps: u32,
    layer_restarts: u32,
    gpu_restarts: u32,
    next_integrity_check: Instant,
    layer_retry_at: Option<Instant>,
    last_layer_error: Option<String>,
    trace_enabled: bool,
}

impl Worker {
    fn new(options: WorkerOptions, source: MediaSource, layer: DisplayLayer) -> Self {
        let kind = source.kind();
        let is_static = source.is_static();
        let hardware_decode = source.hardware_video_decoding();
        let cols = layer.cols;
        let rows = layer.rows;
        let now = Instant::now();
        let auto_flags = AutoPauseFlags::from_options(&options);
        Self {
            interaction: Default::default(),
            effect_redraws: 0,
            redraw_pending: false,
            cache: GifCache::new(if kind == SourceKind::Gif {
                options.gif_cache_mib
            } else {
                0
            }),
            cached_presentations: 0,
            display_size: (layer.host.width(), layer.host.height()),
            options,
            auto_flags,
            playback: Playback::new(),
            source: Some(source),
            kind,
            is_static,
            hardware_decode,
            layer: Some(layer),
            cols,
            rows,
            frame: AsciiFrame::new(cols, rows),
            last_frame: AsciiFrame::new(cols, rows),
            have_presented_frame: false,
            rgba: Vec::new(),
            pending: None,
            last_meta: None,
            pass_last_presented: None,
            resume_target: None,
            last_presented_at: None,
            last_presented_meta: None,
            loop_start: Duration::ZERO,
            loops: 0,
            timeline_started: false,
            static_rendered: false,
            snapshot_saved: false,
            frames_decoded: 0,
            frames_dropped: 0,
            frames_rendered: 0,
            total_decode: Duration::ZERO,
            total_convert: Duration::ZERO,
            total_render: Duration::ZERO,
            manual_pause_count: 0,
            start_wall: now,
            last_wall: now,
            was_paused: false,
            paused_transitions: 0,
            restored_transitions: 0,
            clock_gap_suppressed_ms: 0,
            clock_gaps: 0,
            layer_restarts: 0,
            gpu_restarts: 0,
            next_integrity_check: now + INTEGRITY_CHECK_INTERVAL,
            layer_retry_at: None,
            last_layer_error: None,
            trace_enabled: std::env::var_os("ASCIIFY_TRACE").is_some(),
        }
    }

    fn reasons(&self) -> Vec<String> {
        self.playback
            .holds()
            .iter()
            .map(|reason| reason.as_str().to_string())
            .collect()
    }

    fn status_message(&self) -> WorkerMessage {
        let reasons = self.reasons();
        WorkerMessage::Status {
            state: if reasons.is_empty() {
                "running".into()
            } else {
                "frozen".into()
            },
            reasons,
            active_ms: self.playback.position().as_millis() as u64,
            frames_rendered: self.frames_rendered,
            frames_decoded: self.frames_decoded,
            frames_dropped: self.frames_dropped,
            last_pts_ms: self
                .last_presented_meta
                .map(|meta| meta.pts_ms)
                .unwrap_or(0),
            decoder_open: self.source.is_some(),
            layer_attached: self.layer.is_some(),
            layer_restarts: self.layer_restarts,
            gpu_restarts: self.gpu_restarts,
            loop_restarts: self.loops,
        }
    }

    /// Advance logical time for one event-loop tick. A wall gap larger than the
    /// guard is treated as a missed sleep/notification discontinuity: it is not
    /// added to the animation timeline and never replayed later. Normal wakeups
    /// are a few milliseconds; a genuinely slow decode is also kept out of the
    /// clock so a stall cannot turn into a jump.
    fn advance_clock(&mut self, context: &'static str) {
        let now = Instant::now();
        let delta = now.saturating_duration_since(self.last_wall);
        self.last_wall = now;
        if !self.timeline_started || self.playback.is_paused() {
            return;
        }
        let (effective, gap) = clamp_active_delta(delta);
        if gap {
            self.clock_gaps += 1;
            self.clock_gap_suppressed_ms += delta.as_millis() as u64;
            println!(
                "[worker] CLOCK_GAP_SUPPRESSED gap_ms={} context={} active_ms={}",
                delta.as_millis(),
                context,
                self.playback.position().as_millis()
            );
        } else {
            self.playback.advance(effective);
        }
    }

    fn enter_pause(&mut self) {
        self.interaction = Default::default();
        self.redraw_pending = false;
        self.cache.discard_partial();
        if self.cache.ready() {
            // No live decoder. Keep cursor and pending metadata together.
            self.paused_transitions += 1;
            return;
        }
        let target = if self.is_static {
            ResumeTarget::Start
        } else if let Some(meta) = self.pending.take() {
            ResumeTarget::Pending {
                pts_ms: meta.pts_ms,
            }
        } else if let Some(meta) = self.pass_last_presented {
            ResumeTarget::AfterLast {
                pts_ms: meta.pts_ms.saturating_add(1),
            }
        } else {
            ResumeTarget::Start
        };
        self.resume_target = Some(target);
        self.pending = None;
        // Dropping MediaSource releases the Media Foundation Source Reader (or
        // GIF decoder / image buffer) and decoder surfaces. The RGBA transfer
        // buffer is freed as well. Only the last rendered ASCII frame on the
        // GPU layer and the logical resume position remain.
        self.source = None;
        self.rgba = Vec::new();
        self.paused_transitions += 1;
    }

    fn restore_decoder(&mut self) -> Result<()> {
        if !self.cache.ready() {
            self.reopen_source()?;
        }
        self.restored_transitions += 1;
        Ok(())
    }

    fn reopen_source(&mut self) -> Result<()> {
        let target = self.resume_target.take().unwrap_or(ResumeTarget::Start);
        if self.is_static && self.static_rendered {
            // A static wallpaper is already complete on screen. Keep its
            // decoder released even after leaving the hold.
            self.source = None;
            self.pending = None;
            self.rgba = Vec::new();
            return Ok(());
        }
        let mut source = MediaSource::open(&self.options.source)
            .context("could not reopen media source after pause")?;
        let mut restored = match target {
            ResumeTarget::Pending { pts_ms } | ResumeTarget::AfterLast { pts_ms } => {
                source.seek_into(pts_ms, &mut self.rgba)?
            }
            ResumeTarget::Start => source.seek_into(0, &mut self.rgba)?,
        };
        if restored.is_none() && !self.is_static && matches!(target, ResumeTarget::AfterLast { .. })
        {
            // We paused after the final frame of a pass had been presented and
            // its decoder had not yet noticed EOF. Move to the next loop while
            // the clock stays frozen at the old position.
            let previous = self
                .last_meta
                .context("source ended with no previous frame while restoring")?;
            let duration_ms = previous
                .pts_ms
                .saturating_add(previous.duration_ms.max(1) as u64);
            if duration_ms == 0 {
                bail!("source reported zero loop duration while restoring");
            }
            self.loop_start += Duration::from_millis(duration_ms);
            self.loops += 1;
            self.pass_last_presented = None;
            source
                .restart()
                .context("restarting source during resume")?;
            restored = source.seek_into(0, &mut self.rgba)?;
        }
        let meta = restored.context("source ended before the saved frame could be restored")?;
        self.source = Some(source);
        self.pending = Some(meta);
        self.last_meta = Some(meta);
        Ok(())
    }

    fn check_layer(&mut self, now: Instant) -> Result<()> {
        let mut invalid_reason: Option<&'static str> = None;
        if let Some(layer) = self.layer.as_ref() {
            if layer.renderer.needs_recreate() {
                invalid_reason = Some("gpu_device_lost");
            } else if !layer.host.is_alive() {
                invalid_reason = Some("desktop_host_destroyed");
            } else if let Ok(size) = primary_display_size()
                && size != (layer.host.width(), layer.host.height())
            {
                invalid_reason = Some("display_or_dpi_changed");
            }
        }
        if let Some(reason) = invalid_reason {
            if reason == "gpu_device_lost" {
                self.gpu_restarts += 1;
            }
            let detail = self
                .layer
                .as_ref()
                .and_then(|layer| layer.renderer.lost_reason())
                .unwrap_or_default();
            println!("[worker] layer invalid reason={reason} detail=\"{detail}\" rebuilding=true");
            self.layer = None;
            self.layer_retry_at = Some(now);
            self.last_layer_error = None;
            self.next_integrity_check = now;
        }
        if self.layer.is_none() {
            if let Some(retry_at) = self.layer_retry_at
                && now < retry_at
            {
                return Ok(());
            }
            match DisplayLayer::new(&self.options.style) {
                Ok(mut layer) => {
                    let cols = layer.cols;
                    let rows = layer.rows;
                    let resized = cols != self.cols || rows != self.rows;
                    if self.have_presented_frame {
                        if self.last_frame.cols != cols || self.last_frame.rows != rows {
                            self.last_frame = self.last_frame.resample_nearest(cols, rows)?;
                        }
                        let outcome = layer.renderer.render(&self.last_frame)?;
                        if outcome == PresentOutcome::Presented {
                            layer.host.show();
                            layer.shown = true;
                        } else if layer.renderer.needs_recreate() {
                            self.layer_retry_at = Some(now + Duration::from_millis(100));
                            return Ok(());
                        }
                    }
                    let size = (layer.host.width(), layer.host.height());
                    if self.kind == SourceKind::Gif && (resized || size != self.display_size) {
                        let replay = self.cache.ready();
                        self.cache = GifCache::new(self.options.gif_cache_mib);
                        println!("[worker] gif_cache=reset reason=resize");
                        if replay {
                            self.resume_target = Some(if let Some(pending) = self.pending.take() {
                                ResumeTarget::Pending {
                                    pts_ms: pending.pts_ms,
                                }
                            } else if let Some(last) = self.pass_last_presented {
                                ResumeTarget::AfterLast {
                                    pts_ms: last.pts_ms.saturating_add(1),
                                }
                            } else {
                                ResumeTarget::Start
                            });
                            if !self.playback.is_paused() {
                                self.reopen_source()?;
                            }
                        }
                    }
                    self.display_size = size;
                    self.cols = cols;
                    self.rows = rows;
                    self.frame = AsciiFrame::new(cols, rows);
                    self.layer = Some(layer);
                    self.interaction = Default::default();
                    self.layer_restarts += 1;
                    self.layer_retry_at = None;
                    self.last_layer_error = None;
                    println!(
                        "[worker] layer restored cols={} rows={} resized={} frozen_frame={} frozen={} layer_restarts={} gpu_restarts={}",
                        cols,
                        rows,
                        resized,
                        self.have_presented_frame,
                        self.playback.is_paused(),
                        self.layer_restarts,
                        self.gpu_restarts
                    );
                }
                Err(error) => {
                    let message = format!("{error:#}");
                    if self.last_layer_error.as_deref() != Some(message.as_str()) {
                        println!("[worker] layer rebuild deferred: {message}");
                        self.last_layer_error = Some(message);
                    }
                    self.layer_retry_at = Some(now + LAYER_RETRY_INTERVAL);
                }
            }
        }
        Ok(())
    }

    fn prepare_frame(&mut self, meta: FrameMeta) -> Result<()> {
        if self.cache.ready() {
            self.cache.copy_pending(&mut self.frame);
            return Ok(());
        }
        let convert_start = Instant::now();
        convert_for_display(
            &self.rgba,
            (meta.width, meta.height),
            (self.cols, self.rows),
            self.display_size,
            &self.options.style,
            &mut self.frame,
        )?;
        self.total_convert += convert_start.elapsed();
        self.cache.record(meta, &self.frame);
        Ok(())
    }

    fn convert_and_render(&mut self, meta: FrameMeta, active: Duration) -> Result<PresentOutcome> {
        self.prepare_frame(meta)?;
        if let Some(path) = self.options.snapshot.clone()
            && !self.snapshot_saved
        {
            let layer = self.layer.as_mut().context("desktop layer unavailable")?;
            layer.renderer.save_snapshot(&self.frame, &path)?;
            self.snapshot_saved = true;
            println!("[worker] snapshot written to {}", path.display());
        }
        let render_start = Instant::now();
        let outcome = {
            let layer = self.layer.as_mut().context("desktop layer unavailable")?;
            layer.render(&self.frame)?
        };
        if outcome == PresentOutcome::Presented {
            self.total_render += render_start.elapsed();
            std::mem::swap(&mut self.frame, &mut self.last_frame);
            self.have_presented_frame = true;
            let first_in_timeline = !self.timeline_started;
            self.last_presented_at = Some(active);
            self.last_presented_meta = Some(meta);
            self.pass_last_presented = Some(meta);
            self.frames_rendered += 1;
            if self.cache.ready() {
                self.cached_presentations += 1;
            }
            self.pending = None;
            if self.is_static {
                self.static_rendered = true;
            }
            if first_in_timeline {
                self.timeline_started = true;
                self.last_wall = Instant::now();
                if self.is_static {
                    println!(
                        "[worker] static frame presented {}x{} -> {}x{} cells",
                        meta.width, meta.height, self.cols, self.rows
                    );
                } else {
                    println!(
                        "[worker] first frame shown: source_pts={}ms duration={}ms",
                        meta.pts_ms, meta.duration_ms
                    );
                }
            }
        }
        Ok(outcome)
    }
}

fn apply_auto_hold(worker: &mut Worker, reason: HoldReason, active: bool, source: &str) {
    let changed = if active {
        worker.playback.hold(reason)
    } else {
        worker.playback.release(reason)
    };
    if changed {
        println!(
            "[worker] AUTO_HOLD reason={} active={} holds={} source={} at_ms={} active_ms={} frames={} decoder_open={}",
            reason.as_str(),
            active,
            worker.reasons().join(","),
            source,
            worker.start_wall.elapsed().as_millis(),
            worker.playback.position().as_millis(),
            worker.frames_rendered,
            worker.source.is_some()
        );
    }
}

fn handle_system_event(worker: &mut Worker, event: SystemEvent) {
    match event {
        SystemEvent::Ready {
            wts_registered,
            display_registered,
            hooks_registered,
        } => {
            println!(
                "[worker] watchers ready wts_registered={} display_registered={} hooks={} poll_ms=250",
                wts_registered, display_registered, hooks_registered
            );
            if !wts_registered || !display_registered || hooks_registered == 0 {
                println!(
                    "[worker] watcher warning: one or more notification sources are unavailable"
                );
            }
        }
        SystemEvent::FullscreenChanged { active, info } => {
            println!(
                "[worker] system fullscreen active={} hwnd=0x{:X} class={} pid={} ext={:?} window={:?} monitor={:?} reason=\"{}\" at_ms={}",
                active,
                info.hwnd as usize,
                info.class,
                info.pid,
                info.extended_frame_bounds,
                info.window_rect,
                info.monitor,
                info.reason,
                worker.start_wall.elapsed().as_millis()
            );
            if worker.auto_flags.fullscreen {
                apply_auto_hold(worker, HoldReason::Fullscreen, active, "system-fullscreen");
            }
        }
        SystemEvent::SessionLocked(active) => {
            println!(
                "[worker] system session_locked active={active} at_ms={}",
                worker.start_wall.elapsed().as_millis()
            );
            if worker.auto_flags.session {
                apply_auto_hold(worker, HoldReason::SessionLocked, active, "system-session");
            }
        }
        SystemEvent::Suspended(active) => {
            println!(
                "[worker] system suspended active={active} at_ms={}",
                worker.start_wall.elapsed().as_millis()
            );
            if worker.auto_flags.suspend {
                apply_auto_hold(worker, HoldReason::Suspended, active, "system-power");
            }
        }
        SystemEvent::DisplayOff(active) => {
            println!(
                "[worker] system display_off active={active} at_ms={}",
                worker.start_wall.elapsed().as_millis()
            );
            if worker.auto_flags.display {
                apply_auto_hold(worker, HoldReason::DisplayOff, active, "system-display");
            }
        }
        SystemEvent::Warning(message) => {
            println!("[worker] watcher warning: {message}");
        }
    }
}

fn log_manual_change(worker: &Worker, command: &str) {
    println!(
        "[worker] MANUAL_HOLD command={} holds={} active_ms={} frames={} last_pts={}ms decoder_open={}",
        command,
        worker.reasons().join(","),
        worker.playback.position().as_millis(),
        worker.frames_rendered,
        worker
            .last_presented_meta
            .map(|meta| meta.pts_ms)
            .unwrap_or(0),
        worker.source.is_some()
    );
}

// A late wakeup must not shift the deadline for every subsequent frame.
// Input PTS values are integer milliseconds, e.g. 0, 33, 66, 100 at 30 Hz.
fn frame_slot(time: Duration, fps: u16) -> u128 {
    ((time.as_millis() + 1) * u128::from(fps) - 1) / 1000
}

#[test]
fn fps_cap_is_stable_across_timer_jitter() {
    for fps in [15, 20, 30, 60, 120] {
        for frame in 0..300u64 {
            let time = Duration::from_millis(frame * 1000 / u64::from(fps) + frame % 7);
            assert_eq!(frame_slot(time, fps), u128::from(frame));
        }
    }
    assert_eq!(frame_slot(Duration::from_millis(32), 30), 0);
    assert_eq!(frame_slot(Duration::from_millis(33), 30), 1);
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    enable_dpi_awareness()?;
    let (display_width, display_height) = primary_display_size()?;
    let (tx, rx) = mpsc::channel::<WorkerEvent>();

    let mut ipc_writer: Option<File> = None;
    if let Some(pipe) = options.ipc_pipe.as_deref() {
        let command_file =
            ipc::connect_pipe(&ipc::command_pipe_name(pipe), Duration::from_secs(5))?;
        spawn_ipc_reader(command_file, tx.clone());
        let file = ipc::connect_pipe(&ipc::status_pipe_name(pipe), Duration::from_secs(5))?;
        ipc_writer = Some(file);
        {
            let writer = ipc_writer.as_mut().expect("IPC writer just installed");
            write_message(
                writer,
                &WorkerMessage::Hello {
                    protocol: PROTOCOL_VERSION,
                    pid: std::process::id(),
                    source: options.source.display().to_string(),
                },
            )?;
        }
    }

    let mut watchers: Option<SystemWatchers> = None;
    if options.auto_pause {
        let (system_watchers, system_rx) = SystemWatchers::start()?;
        watchers = Some(system_watchers);
        let event_tx = tx.clone();
        thread::spawn(move || {
            for event in system_rx {
                if event_tx.send(WorkerEvent::System(event)).is_err() {
                    break;
                }
            }
        });
    }

    if options.use_stdin {
        spawn_stdin_reader(tx.clone());
        println!(
            "[worker] interactive commands on stdin: {}",
            interactive_help()
        );
    }

    let source = MediaSource::open(&options.source)?;
    let kind = source.kind();
    let hardware_decode = source.hardware_video_decoding();
    let layer = DisplayLayer::new(&options.style)?;
    let cols = layer.cols;
    let rows = layer.rows;
    println!(
        "[worker] source={} kind={} display={}x{} fps={} auto_pause={} watchers={} hardware_decode={:?}",
        options.source.display(),
        kind.as_str(),
        display_width,
        display_height,
        options.fps,
        options.auto_pause,
        watchers.is_some(),
        hardware_decode
    );
    println!(
        "[worker] layout {}x{} cell={:.2}x{:.2}px glyphs={:?} background={} color={:?}",
        cols,
        rows,
        layer.renderer.layout().cell_width,
        layer.renderer.layout().cell_height,
        options.style.glyph_set,
        color_hex(options.style.background),
        options.style.color_mode
    );
    let paused_for_simulation = options.simulate_auto;
    let mut worker = Worker::new(options, source, layer);
    let mut simulator = if paused_for_simulation {
        let mut steps = simulated_holds(Instant::now());
        steps.reverse();
        println!(
            "[worker] SIMULATED_AUTO schedule enabled: synthetic HoldSet steps, NOT real Windows events"
        );
        Some(steps)
    } else {
        None
    };
    let pause_after = worker.options.pause_after.map(Duration::from_secs_f64);
    let pause_for = Duration::from_secs_f64(worker.options.pause_for);
    let duration_limit = worker.options.duration.map(Duration::from_secs_f64);
    let _keepalive_tx = tx;
    let mut auto_pause_done = pause_after.is_none();
    let simulate_gpu_loss_at = worker
        .options
        .simulate_gpu_loss_after
        .map(|seconds| worker.start_wall + Duration::from_secs_f64(seconds));
    let mut gpu_loss_simulated = false;
    let mut auto_resume_at: Option<Instant> = None;
    let mut pending_events: VecDeque<WorkerEvent> = VecDeque::new();
    let mut next_wait = Duration::ZERO;
    let mut quit = false;
    let mut status_dirty = true;
    let mut last_status_push = Instant::now();
    let mut last_status_key: Option<(Vec<String>, bool, bool)> = None;
    let result: Result<()> = (|| {
        loop {
            if pending_events.is_empty() {
                match rx.recv_timeout(next_wait) {
                    Ok(event) => pending_events.push_back(event),
                    Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {}
                }
            }
            next_wait = Duration::ZERO;
            while let Ok(event) = rx.try_recv() {
                pending_events.push_back(event);
            }

            let now = Instant::now();
            if let Some(steps) = simulator.as_mut() {
                while steps.last().is_some_and(|step| step.at <= now) {
                    if let Some(step) = steps.pop()
                        && worker.auto_flags.allows(step.reason)
                    {
                        apply_auto_hold(
                            &mut worker,
                            step.reason,
                            step.active,
                            "SIMULATED_HOLDSET_NOT_A_WINDOWS_EVENT",
                        );
                    }
                }
                if steps.is_empty() {
                    simulator = None;
                    println!("[worker] SIMULATED_AUTO schedule complete");
                }
            }

            while let Some(event) = pending_events.pop_front() {
                match event {
                    WorkerEvent::Command(command) => match command {
                        Command::Pause => {
                            if worker.playback.hold(HoldReason::Manual) {
                                worker.manual_pause_count += 1;
                            }
                            status_dirty = true;
                            log_manual_change(&worker, "pause");
                        }
                        Command::Resume => {
                            if worker.playback.release(HoldReason::Manual) {
                                worker.manual_pause_count += 1;
                            }
                            status_dirty = true;
                            log_manual_change(&worker, "resume");
                        }
                        Command::Toggle => {
                            worker.playback.toggle_manual();
                            worker.manual_pause_count += 1;
                            status_dirty = true;
                            log_manual_change(&worker, "toggle");
                        }
                        Command::Status => status_dirty = true,
                        Command::Quit => quit = true,
                    },
                    WorkerEvent::IpcDisconnected => {
                        println!("[worker] IPC channel disconnected; shutting down");
                        quit = true;
                    }
                    WorkerEvent::System(event) => {
                        handle_system_event(&mut worker, event);
                        status_dirty = true;
                    }
                }
            }

            if let Some(resume_at) = auto_resume_at
                && Instant::now() >= resume_at
            {
                worker.playback.release(HoldReason::Manual);
                auto_resume_at = None;
                worker.last_wall = Instant::now();
                status_dirty = true;
                println!(
                    "[worker] AUTO_PAUSE_END active_ms={} frames={} last_pts={}ms",
                    worker.playback.position().as_millis(),
                    worker.frames_rendered,
                    worker
                        .last_presented_meta
                        .map(|meta| meta.pts_ms)
                        .unwrap_or(0)
                );
            }

            let paused = worker.playback.is_paused();
            if paused && !worker.was_paused {
                worker.enter_pause();
                worker.was_paused = true;
                worker.last_wall = Instant::now();
                status_dirty = true;
                println!(
                    "[worker] PAUSED reasons={} active_ms={} frames={} last_pts={}ms decoder_released=true",
                    worker.reasons().join(","),
                    worker.playback.position().as_millis(),
                    worker.frames_rendered,
                    worker
                        .last_presented_meta
                        .map(|meta| meta.pts_ms)
                        .unwrap_or(0)
                );
            } else if !paused && worker.was_paused {
                let before = worker.playback.position().as_millis();
                worker.restore_decoder()?;
                worker.was_paused = false;
                worker.last_wall = Instant::now();
                status_dirty = true;
                println!(
                    "[worker] RESUMED active_ms={} before_restore_ms={} frames={} last_pts={}ms pending_pts={}ms source_pts_restore={}",
                    worker.playback.position().as_millis(),
                    before,
                    worker.frames_rendered,
                    worker
                        .last_presented_meta
                        .map(|meta| meta.pts_ms)
                        .unwrap_or(0),
                    worker.pending.map(|meta| meta.pts_ms).unwrap_or(0),
                    worker.restored_transitions
                );
            }

            let now = Instant::now();
            if worker.playback.is_paused() {
                worker.last_wall = now;
            } else if worker.timeline_started {
                worker.advance_clock("loop");
            } else {
                worker.last_wall = now;
            }

            if worker.timeline_started
                && !auto_pause_done
                && let Some(after) = pause_after
                && !worker.playback.is_paused()
                && worker.playback.position() >= after
            {
                auto_pause_done = true;
                worker.playback.hold(HoldReason::Manual);
                worker.manual_pause_count += 1;
                auto_resume_at = Some(Instant::now() + pause_for);
                status_dirty = true;
                println!(
                    "[worker] AUTO_PAUSE_BEGIN active_ms={} frames={} last_pts={}ms planned_ms={}",
                    worker.playback.position().as_millis(),
                    worker.frames_rendered,
                    worker
                        .last_presented_meta
                        .map(|meta| meta.pts_ms)
                        .unwrap_or(0),
                    pause_for.as_millis()
                );
                continue;
            }

            if let Some(limit) = duration_limit
                && worker.playback.position() >= limit
            {
                break;
            }
            if quit {
                break;
            }

            let now = Instant::now();
            if now >= worker.next_integrity_check {
                worker.next_integrity_check = now + INTEGRITY_CHECK_INTERVAL;
                worker.check_layer(now)?;
            }

            // Advance effects independently of the source clock. A still or
            // slow GIF needs no extra decode/conversion for pointer motion.
            let interactive =
                !worker.playback.is_paused() && worker.options.style.interaction.enabled();
            if interactive && let Some(layer) = worker.layer.as_mut() {
                worker.redraw_pending |= worker
                    .interaction
                    .tick(&worker.options.style.interaction, &mut layer.renderer);
                let frame_due = worker.pending.is_some_and(|meta| {
                    worker.playback.position()
                        >= worker.loop_start + Duration::from_millis(meta.pts_ms)
                });
                if worker.redraw_pending
                    && worker.have_presented_frame
                    && !frame_due
                    && layer.renderer.redraw()? == PresentOutcome::Presented
                {
                    worker.redraw_pending = false;
                    worker.effect_redraws += 1;
                }
            }
            let mut paused_wait = false;
            if worker.playback.is_paused() || (worker.is_static && worker.static_rendered) {
                paused_wait = true;
            } else {
                if !gpu_loss_simulated
                    && simulate_gpu_loss_at.is_some_and(|at| Instant::now() >= at)
                    && let Some(layer) = worker.layer.as_ref()
                {
                    gpu_loss_simulated = true;
                    println!(
                        "[worker] SIMULATED_GPU_LOSS diagnostic device destroy at_ms={}",
                        worker.start_wall.elapsed().as_millis()
                    );
                    layer.renderer.destroy_device_for_test();
                    worker.next_integrity_check = Instant::now();
                    continue;
                }
                if worker.pending.is_none() {
                    let decode_start = Instant::now();
                    let decoded = if worker.cache.ready() {
                        worker.cache.next_meta()
                    } else {
                        let decoded = worker
                            .source
                            .as_mut()
                            .context("media source is closed while running")?
                            .decode_into(&mut worker.rgba)?;
                        worker.total_decode += decode_start.elapsed();
                        decoded
                    };
                    if worker.timeline_started && !worker.playback.is_paused() {
                        worker.advance_clock("decode");
                    }
                    match decoded {
                        Some(meta) => {
                            if !worker.cache.ready()
                                && worker.trace_enabled
                                && worker.frames_decoded < 12
                            {
                                println!(
                                    "[trace] decoded frame={} pts={}ms duration={}ms active_ms={}",
                                    worker.frames_decoded + 1,
                                    meta.pts_ms,
                                    meta.duration_ms,
                                    worker.playback.position().as_millis()
                                );
                            }
                            worker.last_meta = Some(meta);
                            worker.pending = Some(meta);
                            if !worker.cache.ready() {
                                worker.frames_decoded += 1;
                            }
                        }
                        None => {
                            if worker.is_static {
                                bail!("static image decoder ended before presenting its frame");
                            }
                            let previous = worker
                                .last_meta
                                .context("source ended before producing a frame")?;
                            let duration_ms = previous
                                .pts_ms
                                .saturating_add(previous.duration_ms.max(1) as u64);
                            if duration_ms == 0 {
                                bail!("source reported zero loop duration");
                            }
                            if worker.trace_enabled {
                                println!(
                                    "[trace] loop boundary previous_pts={}ms duration={}ms loop_start_ms={} active_ms={}",
                                    previous.pts_ms,
                                    duration_ms,
                                    worker.loop_start.as_millis(),
                                    worker.playback.position().as_millis()
                                );
                            }
                            worker.loop_start += Duration::from_millis(duration_ms);
                            worker.loops += 1;
                            worker.pass_last_presented = None;
                            if worker.cache.rewind() {
                                worker.source = None;
                                worker.rgba = Vec::new();
                            } else {
                                worker
                                    .source
                                    .as_mut()
                                    .context("media source is closed at loop boundary")?
                                    .restart()
                                    .context("restarting source at loop boundary")?;
                            }
                            continue;
                        }
                    }
                }

                let Some(meta) = worker.pending else {
                    continue;
                };
                let active = worker.playback.position();
                if active < worker.loop_start {
                    next_wait = Duration::from_millis(4);
                    continue;
                }
                let relative = active - worker.loop_start;
                let due = Duration::from_millis(meta.pts_ms);
                if relative < due {
                    let wait = (due - relative)
                        .min(Duration::from_millis(4))
                        .max(Duration::from_millis(1));
                    next_wait = wait;
                    continue;
                }

                let cap_allows = worker
                    .last_presented_at
                    .map(|last| {
                        frame_slot(active, worker.options.fps)
                            > frame_slot(last, worker.options.fps)
                    })
                    .unwrap_or(true);
                if !cap_allows {
                    if worker.trace_enabled {
                        println!(
                            "[trace] drop pts={}ms active_ms={} last_present_ms={}",
                            meta.pts_ms,
                            active.as_millis(),
                            worker
                                .last_presented_at
                                .map(|value| value.as_millis())
                                .unwrap_or(0)
                        );
                    }
                    if worker.cache.collecting() {
                        worker.prepare_frame(meta)?;
                    }
                    worker.frames_dropped += 1;
                    worker.pending = None;
                    continue;
                }

                if worker.layer.is_none() {
                    worker.check_layer(Instant::now())?;
                    if worker.layer.is_none() {
                        next_wait = Duration::from_millis(50);
                        continue;
                    }
                }
                let outcome = worker.convert_and_render(meta, active)?;
                match outcome {
                    PresentOutcome::Presented => {
                        worker.redraw_pending = false;
                        if worker.is_static {
                            // A static wallpaper must not keep decoding or
                            // presenting; the loop waits for events instead.
                        }
                        if worker.trace_enabled
                            && (worker.frames_rendered < 12
                                || worker.frames_rendered.is_multiple_of(30))
                        {
                            println!(
                                "[trace] present frame={} pts={}ms active_ms={}",
                                worker.frames_rendered,
                                meta.pts_ms,
                                active.as_millis()
                            );
                        }
                        if worker.frames_rendered == 1 || worker.frames_rendered.is_multiple_of(150)
                        {
                            println!(
                                "[worker] progress frames={} decoded={} dropped={} loops={} active={:.3}s source_pts={}ms",
                                worker.frames_rendered,
                                worker.frames_decoded,
                                worker.frames_dropped,
                                worker.loops,
                                active.as_secs_f64(),
                                meta.pts_ms
                            );
                        }
                    }
                    PresentOutcome::Retry => {
                        if worker
                            .layer
                            .as_ref()
                            .is_some_and(|layer| layer.renderer.needs_recreate())
                        {
                            let detail = worker
                                .layer
                                .as_ref()
                                .and_then(|layer| layer.renderer.lost_reason())
                                .unwrap_or_else(|| "surface lost".into());
                            worker.gpu_restarts += 1;
                            println!(
                                "[worker] GPU device/surface lost; rebuilding detail=\"{detail}\" gpu_restarts={}",
                                worker.gpu_restarts
                            );
                            worker.layer = None;
                            worker.layer_retry_at = Some(Instant::now());
                            worker.last_layer_error = None;
                            worker.next_integrity_check = Instant::now();
                        }
                        next_wait = Duration::from_millis(1);
                        continue;
                    }
                }
            }

            let now = Instant::now();
            let key = (
                worker.reasons(),
                worker.source.is_some(),
                worker.layer.is_some(),
            );
            if last_status_key.as_ref() != Some(&key) {
                status_dirty = true;
                last_status_key = Some(key);
            }
            if status_dirty
                || now.saturating_duration_since(last_status_push) >= STATUS_PUSH_INTERVAL
            {
                let message = worker.status_message();
                if let Some(writer) = ipc_writer.as_mut()
                    && let Err(error) = write_message(writer, &message)
                {
                    println!("[worker] IPC status write failed: {error:#}");
                    quit = true;
                }
                status_dirty = false;
                last_status_push = now;
            }
            if quit {
                break;
            }
            if paused_wait {
                next_wait = Duration::from_millis(if interactive { 16 } else { 250 });
            }
        }
        Ok(())
    })();

    if let Some(path) = &worker.options.snapshot
        && !worker.snapshot_saved
    {
        println!(
            "[worker] warning: snapshot was requested but no frame was rendered ({})",
            path.display()
        );
    }
    let wall = worker.start_wall.elapsed().as_secs_f64();
    let active = worker.playback.position().as_secs_f64();
    println!(
        "[worker] summary kind={} hardware_decode={:?} static={} active_seconds={:.3} wall_seconds={:.3} frames_rendered={} frames_decoded={} frames_dropped={} loops={} cols={} rows={} decode_avg_ms={:.3} convert_avg_ms={:.3} render_avg_ms={:.3} effective_fps={:.1} manual_commands={} paused_transitions={} restored_transitions={} layer_restarts={} gpu_restarts={} clock_gaps={} suppressed_gap_ms={}",
        worker.kind.as_str(),
        worker.hardware_decode,
        worker.is_static,
        active,
        wall,
        worker.frames_rendered,
        worker.frames_decoded,
        worker.frames_dropped,
        worker.loops,
        worker.cols,
        worker.rows,
        worker.total_decode.as_secs_f64() * 1000.0 / worker.frames_decoded.max(1) as f64,
        worker.total_convert.as_secs_f64() * 1000.0 / worker.frames_rendered.max(1) as f64,
        worker.total_render.as_secs_f64() * 1000.0 / worker.frames_rendered.max(1) as f64,
        worker.frames_rendered as f64 / active.max(0.001),
        worker.manual_pause_count,
        worker.paused_transitions,
        worker.restored_transitions,
        worker.layer_restarts,
        worker.gpu_restarts,
        worker.clock_gaps,
        worker.clock_gap_suppressed_ms,
    );

    if worker.options.style.interaction.enabled() {
        println!("[worker] interactive_redraws={}", worker.effect_redraws);
    }
    if worker.kind == SourceKind::Gif {
        println!(
            "[worker] gif_cache_summary limit_mib={} bytes={} cached_presentations={}",
            worker.options.gif_cache_mib,
            worker.cache.bytes(),
            worker.cached_presentations
        );
    }

    // Explicit order: GPU surface/renderer -> host HWND -> watcher thread/IPC.
    drop(worker.layer.take());
    worker.source = None;
    drop(watchers);
    println!("[worker] desktop layer released");

    if let Err(error) = &result
        && let Some(writer) = ipc_writer.as_mut()
    {
        let _ = write_message(
            writer,
            &WorkerMessage::Error {
                message: format!("{error:#}"),
            },
        );
    }
    if let Some(writer) = ipc_writer.as_mut() {
        let _ = write_message(
            writer,
            &WorkerMessage::Bye {
                reason: if result.is_ok() {
                    "worker_exit".into()
                } else {
                    "worker_error".into()
                },
                active_ms: worker.playback.position().as_millis() as u64,
                frames_rendered: worker.frames_rendered,
            },
        );
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn cache_budget_is_bounded_and_can_be_disabled() {
        assert_eq!(
            parse_options(&args(&["--source", "x.gif"]))
                .unwrap()
                .gif_cache_mib,
            32
        );
        for value in ["0", "256"] {
            assert_eq!(
                parse_options(&args(&["--source", "x.gif", "--gif-cache-mib", value]))
                    .unwrap()
                    .gif_cache_mib,
                value.parse::<u16>().unwrap()
            );
        }
        for value in ["-1", "257", "oops"] {
            assert!(
                parse_options(&args(&["--source", "x.gif", "--gif-cache-mib", value])).is_err()
            );
        }
    }

    #[test]
    fn parses_required_source_and_style_options() {
        let options = parse_options(&args(&[
            "--source",
            "clip.mp4",
            "--fps",
            "24",
            "--columns",
            "120",
            "--fit",
            "fill",
            "--zoom",
            "125",
            "--offset-x",
            "-15",
            "--offset-y",
            "42",
            "--glyphs",
            "braille",
            "--color",
            "tint",
            "--background",
            "#102030",
            "--foreground",
            "AABBCC",
            "--no-stdin",
        ]))
        .unwrap();
        assert_eq!(options.source, PathBuf::from("clip.mp4"));
        assert_eq!(options.fps, 24);
        assert_eq!(options.style.columns, 120);
        assert_eq!(options.style.fit, asciify_core::FitMode::Fill);
        assert_eq!(options.style.zoom, 125);
        assert_eq!(options.style.offset_x, -15);
        assert_eq!(options.style.offset_y, 42);
        assert_eq!(options.style.glyph_set, GlyphSet::Braille);
        assert_eq!(options.style.color_mode, ColorMode::Tint);
        assert_eq!(options.style.background, [0x10, 0x20, 0x30]);
        assert_eq!(options.style.foreground, [0xAA, 0xBB, 0xCC]);
        assert!(!options.use_stdin);
        assert!(options.duration.is_none());
        assert!(options.auto_pause);
        assert!(options.simulate_gpu_loss_after.is_none());
    }

    #[test]
    fn rejects_missing_source_and_invalid_values() {
        assert!(parse_options(&args(&[])).is_err());
        assert!(parse_options(&args(&["--source", "a.mp4", "--fps", "0"])).is_err());
        assert!(parse_options(&args(&["--source", "a.mp4", "--columns", "8"])).is_err());
        assert!(parse_options(&args(&["--source", "a.mp4", "--background", "#12345"])).is_err());
        assert!(parse_options(&args(&["--source", "a.mp4", "--duration", "0"])).is_err());
        assert!(parse_options(&args(&["--source", "a.mp4", "--unknown"])).is_err());
    }

    #[test]
    fn parses_automated_pause_flags() {
        let options = parse_options(&args(&[
            "--source",
            "a.gif",
            "--pause-after",
            "2.5",
            "--pause-for",
            "1.25",
            "--duration",
            "8",
        ]))
        .unwrap();
        assert_eq!(options.pause_after, Some(2.5));
        assert_eq!(options.pause_for, 1.25);
        assert_eq!(options.duration, Some(8.0));
    }

    #[test]
    fn parses_lifecycle_debug_flags() {
        let options = parse_options(&args(&[
            "--source",
            "a.gif",
            "--no-auto-pause",
            "--no-stdin",
            "--ipc-pipe",
            r"\\.\pipe\ASCIIfy.Test",
            "--simulate-auto",
        ]))
        .unwrap_err();
        assert!(options.to_string().contains("simulate-auto"));

        let options = parse_options(&args(&[
            "--source",
            "a.gif",
            "--no-auto-pause",
            "--no-stdin",
            "--ipc-pipe",
            r"\\.\pipe\ASCIIfy.Test",
        ]))
        .unwrap();
        assert!(!options.auto_pause);
        assert!(!options.use_stdin);
        assert_eq!(options.ipc_pipe.as_deref(), Some(r"\\.\pipe\ASCIIfy.Test"));
    }

    #[test]
    fn per_reason_auto_pause_flags_are_independent() {
        let options = parse_options(&args(&[
            "--source",
            "a.gif",
            "--no-auto-fullscreen",
            "--no-auto-display",
        ]))
        .unwrap();
        assert!(options.auto_pause);
        assert!(!options.pause_fullscreen);
        assert!(options.pause_session);
        assert!(options.pause_suspend);
        assert!(!options.pause_display);
        let flags = AutoPauseFlags::from_options(&options);
        assert!(!flags.allows(HoldReason::Fullscreen));
        assert!(flags.allows(HoldReason::SessionLocked));
        assert!(flags.allows(HoldReason::Suspended));
        assert!(!flags.allows(HoldReason::DisplayOff));
        assert!(flags.allows(HoldReason::Manual));

        let all_off = parse_options(&args(&["--source", "a.gif", "--no-auto-pause"])).unwrap();
        assert!(!all_off.auto_pause);
        assert!(!all_off.pause_fullscreen);
        assert!(!all_off.pause_session);
        assert!(!all_off.pause_suspend);
        assert!(!all_off.pause_display);
    }

    #[test]
    fn large_clock_gap_is_dropped_not_replayed() {
        assert_eq!(
            clamp_active_delta(Duration::from_millis(33)),
            (Duration::from_millis(33), false)
        );
        assert_eq!(
            clamp_active_delta(Duration::from_millis(1001)),
            (Duration::ZERO, true)
        );
        let sim = simulated_holds(Instant::now());
        assert_eq!(sim.len(), 8);
        assert!(sim.windows(2).all(|pair| pair[0].at <= pair[1].at));
    }
}
