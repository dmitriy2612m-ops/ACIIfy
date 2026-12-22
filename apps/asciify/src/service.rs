use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use asciify_core::{AppSettings, AsciiStyle, ColorMode, GlyphSet, PauseSettings, Profile};
use eframe::egui;

use crate::ipc::{
    self, ControlMessage, WorkerMessage, command_pipe_name, pipe_name, status_pipe_name,
};
use crate::logging;

const MAX_RESTARTS: u32 = 3;
const BASE_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(2);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);
const DISCONNECT_GRACE: Duration = Duration::from_millis(300);
const STABLE_WORKER_UPTIME: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicePhase {
    Stopped,
    Starting,
    Running,
    Retrying,
    Error,
}

#[derive(Debug, Clone, Default)]
pub struct WorkerStatus {
    pub state: String,
    pub reasons: Vec<String>,
    pub active_ms: u64,
    pub frames_rendered: u64,
    pub frames_decoded: u64,
    pub frames_dropped: u64,
    pub last_pts_ms: u64,
    pub decoder_open: bool,
    pub layer_attached: bool,
    pub layer_restarts: u32,
    pub gpu_restarts: u32,
    pub loop_restarts: u32,
}

impl WorkerStatus {
    pub fn is_frozen(&self) -> bool {
        self.state == "frozen" || !self.reasons.is_empty()
    }
}

#[derive(Debug, Clone)]
struct WorkerLaunch {
    source: PathBuf,
    style: AsciiStyle,
    target_fps: u16,
    pause: PauseSettings,
    software_decode: bool,
    gif_cache_mib: u16,
}

impl WorkerLaunch {
    fn from_profile(profile: &Profile, settings: &AppSettings) -> Self {
        Self {
            source: profile.source.clone(),
            style: profile.style.clone(),
            target_fps: profile.target_fps,
            pause: settings.pause.clone(),
            software_decode: settings.software_decode,
            gif_cache_mib: settings.gif_cache_mib.min(256),
        }
    }

    fn args(&self, base_pipe: &str) -> Vec<String> {
        let mut args = vec![
            "worker".to_string(),
            "--source".into(),
            self.source.display().to_string(),
            "--fps".into(),
            self.target_fps.to_string(),
            "--columns".into(),
            self.style.columns.to_string(),
            "--zoom".into(),
            self.style.zoom.to_string(),
            "--offset-x".into(),
            self.style.offset_x.to_string(),
            "--offset-y".into(),
            self.style.offset_y.to_string(),
            "--fit".into(),
            match self.style.fit {
                asciify_core::FitMode::Stretch => "stretch",
                asciify_core::FitMode::Fit => "fit",
                asciify_core::FitMode::Fill => "fill",
            }
            .into(),
            "--gif-cache-mib".into(),
            self.gif_cache_mib.to_string(),
            "--symbols-json".into(),
            serde_json::to_string(&self.style.symbols).expect("serializable symbol settings"),
            "--interaction-json".into(),
            serde_json::to_string(&self.style.interaction).expect("serializable effects"),
            "--glyphs".into(),
            match self.style.glyph_set {
                GlyphSet::Ascii => "ascii",
                GlyphSet::Blocks => "blocks",
                GlyphSet::Braille => "braille",
            }
            .into(),
            "--color".into(),
            match self.style.color_mode {
                ColorMode::Original => "original",
                ColorMode::Monochrome => "mono",
                ColorMode::Tint => "tint",
            }
            .into(),
            "--background".into(),
            hex(self.style.background),
            "--foreground".into(),
            hex(self.style.foreground),
            "--tint-strength".into(),
            format!("{:.4}", self.style.tint_strength),
            "--contrast".into(),
            format!("{:.4}", self.style.contrast),
            "--gamma".into(),
            format!("{:.4}", self.style.gamma),
            "--no-stdin".into(),
            "--ipc-pipe".into(),
            base_pipe.to_string(),
        ];
        if !self.pause.fullscreen {
            args.push("--no-auto-fullscreen".into());
        }
        if !self.pause.session_lock {
            args.push("--no-auto-session".into());
        }
        if !self.pause.suspend {
            args.push("--no-auto-suspend".into());
        }
        if !self.pause.display_off {
            args.push("--no-auto-display".into());
        }
        args
    }
}

fn hex(color: [u8; 3]) -> String {
    format!("#{:02X}{:02X}{:02X}", color[0], color[1], color[2])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServicePipeKind {
    Commands,
    Status,
}

enum ServiceEvent {
    Accepted {
        generation: u64,
        kind: ServicePipeKind,
        result: std::result::Result<File, String>,
    },
    Message {
        generation: u64,
        message: WorkerMessage,
    },
    Disconnected {
        generation: u64,
    },
}

struct ActiveWorker {
    child: Child,
    generation: u64,
    pid: u32,
    started: Instant,
}

fn exit_description(status: &ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("код {code}"),
        None => "завершён системой".into(),
    }
}

fn terminate_child(child: &mut Child) -> ExitStatus {
    if let Ok(Some(status)) = child.try_wait() {
        return status;
    }
    let _ = child.kill();
    child.wait().unwrap_or_else(|_| ExitStatus::default())
}

fn spawn_worker_reader(
    file: File,
    generation: u64,
    sender: Sender<ServiceEvent>,
    ctx: egui::Context,
) {
    thread::spawn(move || {
        let reader = BufReader::new(file);
        for line in reader.lines() {
            let line = match line {
                Ok(line) => line,
                Err(error) => {
                    logging::log(format!("GUI: чтение статуса worker прервано: {error}"));
                    break;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            match ipc::parse_worker_message(trimmed) {
                Ok(message) => {
                    if sender
                        .send(ServiceEvent::Message {
                            generation,
                            message,
                        })
                        .is_err()
                    {
                        return;
                    }
                    ctx.request_repaint();
                }
                Err(error) => {
                    logging::log(format!("GUI: некорректное сообщение worker: {error:#}"));
                }
            }
        }
        let _ = sender.send(ServiceEvent::Disconnected { generation });
        ctx.request_repaint();
    });
}

/// Supervises the headless wallpaper worker for the GUI controller. The
/// controller process owns the window, tray, profile storage and preview;
/// frames never travel through IPC.
pub struct WallpaperService {
    ctx: egui::Context,
    event_tx: Sender<ServiceEvent>,
    event_rx: Receiver<ServiceEvent>,
    desired: Option<WorkerLaunch>,
    active: Option<ActiveWorker>,
    writer: Option<File>,
    status_connected: bool,
    connected: bool,
    accepting_deadline: Option<Instant>,
    disconnected_at: Option<Instant>,
    failures: u32,
    retry_at: Option<Instant>,
    phase: ServicePhase,
    pub status: Option<WorkerStatus>,
    pub manual_pause: bool,
    pub last_error: Option<String>,
    generation: u64,
    last_logged_restart: Option<String>,
}

impl WallpaperService {
    pub fn new(ctx: egui::Context) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        Self {
            ctx,
            event_tx,
            event_rx,
            desired: None,
            active: None,
            writer: None,
            status_connected: false,
            connected: false,
            accepting_deadline: None,
            disconnected_at: None,
            failures: 0,
            retry_at: None,
            phase: ServicePhase::Stopped,
            status: None,
            manual_pause: false,
            last_error: None,
            generation: 0,
            last_logged_restart: None,
        }
    }

    pub fn phase(&self) -> ServicePhase {
        self.phase
    }

    pub fn worker_pid(&self) -> Option<u32> {
        self.active.as_ref().map(|active| active.pid)
    }

    fn try_send(&mut self, control: &ControlMessage) -> Option<String> {
        let writer = self.writer.as_mut()?;
        match ipc::write_message(writer, control) {
            Ok(()) => None,
            Err(error) => Some(format!("не удалось передать команду worker: {error:#}")),
        }
    }

    fn maybe_mark_connected(&mut self) {
        if self.connected || self.writer.is_none() || !self.status_connected {
            return;
        }
        self.connected = true;
        self.accepting_deadline = None;
        self.disconnected_at = None;
        self.phase = ServicePhase::Running;
        self.last_error = None;
        self.last_logged_restart = None;
        let pid = self.worker_pid();
        logging::log(format!("GUI: worker подключён pid={pid:?}"));
        if self.manual_pause
            && let Some(error) = self.try_send(&ControlMessage::Pause)
        {
            self.last_error = Some(error.clone());
            logging::log(format!("GUI: {error}"));
            self.fail_active(error);
            return;
        }
        self.ctx.request_repaint();
    }

    fn spawn_attempt(&mut self) -> Result<()> {
        let launch = self
            .desired
            .clone()
            .context("нет профиля для запуска worker")?;
        self.generation += 1;
        let generation = self.generation;
        let base_pipe = pipe_name(std::process::id(), generation);
        let commands = command_pipe_name(&base_pipe);
        let statuses = status_pipe_name(&base_pipe);
        let commands_server = ipc::create_pipe_server(&commands)
            .with_context(|| format!("не удалось создать канал команд {commands}"))?;
        let statuses_server = ipc::create_pipe_server(&statuses)
            .with_context(|| format!("не удалось создать канал статуса {statuses}"))?;
        for (kind, server) in [
            (ServicePipeKind::Commands, commands_server),
            (ServicePipeKind::Status, statuses_server),
        ] {
            let event_tx = self.event_tx.clone();
            let ctx = self.ctx.clone();
            thread::Builder::new()
                .name("asciify-gui-pipe-accept".into())
                .spawn(move || {
                    let result = ipc::accept_pipe(server).map_err(|error| format!("{error:#}"));
                    let _ = event_tx.send(ServiceEvent::Accepted {
                        generation,
                        kind,
                        result,
                    });
                    ctx.request_repaint();
                })
                .context("не удалось запустить поток ожидания IPC worker")?;
        }

        let executable = std::env::current_exe().context("не удалось найти asciify.exe")?;
        let args = launch.args(&base_pipe);
        let mut command = Command::new(&executable);
        command.args(&args).stdin(Stdio::null());
        command
            .env("ASCIIFY_GUI_PID", std::process::id().to_string())
            .env(
                "ASCIIFY_INCLUDE_MAXIMIZED",
                if launch.pause.include_maximized {
                    "1"
                } else {
                    "0"
                },
            )
            .env(
                "ASCIIFY_RESUME_DELAY_MS",
                launch.pause.resume_delay_ms.to_string(),
            );
        if launch.software_decode {
            command.env("ASCIIFY_DISABLE_HARDWARE_DECODE", "1");
        }
        if let Some((stdout, stderr)) = logging::worker_stdio() {
            command
                .stdout(Stdio::from(stdout))
                .stderr(Stdio::from(stderr));
        }
        let child = command
            .spawn()
            .with_context(|| format!("не удалось запустить worker {}", executable.display()))?;
        let pid = child.id();
        logging::log(format!(
            "GUI: запущен worker pid={pid} generation={generation} source={}",
            launch.source.display()
        ));
        self.active = Some(ActiveWorker {
            child,
            generation,
            pid,
            started: Instant::now(),
        });
        self.writer = None;
        self.status_connected = false;
        self.connected = false;
        self.status = None;
        self.accepting_deadline = Some(Instant::now() + STARTUP_TIMEOUT);
        self.disconnected_at = None;
        self.retry_at = None;
        self.phase = ServicePhase::Starting;
        Ok(())
    }

    fn fail_active(&mut self, reason: String) {
        self.writer = None;
        self.status_connected = false;
        self.connected = false;
        self.accepting_deadline = None;
        self.disconnected_at = None;
        self.status = None;
        let Some(mut active) = self.active.take() else {
            return;
        };
        let uptime = active.started.elapsed();
        let exit = terminate_child(&mut active.child);
        logging::log(format!(
            "GUI: worker остановлен generation={} uptime={:.2}s cause={reason} exit={}",
            active.generation,
            uptime.as_secs_f64(),
            exit_description(&exit)
        ));
        if self.desired.is_none() {
            self.phase = ServicePhase::Stopped;
            self.retry_at = None;
            return;
        }
        if uptime >= STABLE_WORKER_UPTIME {
            self.failures = 0;
        }
        self.failures += 1;
        let full_reason = format!("{reason} ({})", exit_description(&exit));
        self.last_error = Some(full_reason.clone());
        if self.failures > MAX_RESTARTS {
            self.phase = ServicePhase::Error;
            self.retry_at = None;
            logging::log(format!(
                "GUI: исчерпан лимит перезапусков worker: {full_reason}"
            ));
        } else {
            let shift = self.failures.saturating_sub(1).min(4);
            let delay = BASE_BACKOFF.saturating_mul(1u32 << shift).min(MAX_BACKOFF);
            self.retry_at = Some(Instant::now() + delay);
            self.phase = ServicePhase::Retrying;
            logging::log(format!(
                "GUI: worker будет перезапущен через {} мс (попытка {}/{})",
                delay.as_millis(),
                self.failures + 1,
                MAX_RESTARTS + 1
            ));
        }
        self.ctx.request_repaint();
    }

    fn stop_worker_sync(&mut self) {
        if let Some(mut writer) = self.writer.take() {
            let _ = ipc::write_message(&mut writer, &ControlMessage::Shutdown);
        }
        self.status_connected = false;
        self.connected = false;
        self.accepting_deadline = None;
        self.disconnected_at = None;
        self.status = None;
        let Some(mut active) = self.active.take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match active.child.try_wait() {
                Ok(Some(status)) => {
                    logging::log(format!(
                        "GUI: worker pid={} остановлен штатно ({})",
                        active.pid,
                        exit_description(&status)
                    ));
                    break;
                }
                _ if Instant::now() >= deadline => {
                    let _ = active.child.kill();
                    let _ = active.child.wait();
                    logging::log(format!(
                        "GUI: worker pid={} не остановился за 3 с и был завершён принудительно",
                        active.pid
                    ));
                    break;
                }
                _ => thread::sleep(Duration::from_millis(15)),
            }
        }
    }

    /// Stops the old worker, stores the launch parameters and starts a fresh
    /// worker. Manual pause, if active, is re-applied once the new worker
    /// connects.
    pub fn apply(&mut self, profile: &Profile, settings: &AppSettings) -> Result<()> {
        self.stop_worker_sync();
        self.desired = Some(WorkerLaunch::from_profile(profile, settings));
        self.failures = 0;
        self.retry_at = None;
        self.last_error = None;
        self.last_logged_restart = None;
        if let Err(error) = self.spawn_attempt() {
            let message = format!("не удалось запустить worker: {error:#}");
            logging::log(format!("GUI: {message}"));
            self.last_error = Some(message.clone());
            self.phase = ServicePhase::Error;
            self.active = None;
            self.writer = None;
            return Err(anyhow!(message));
        }
        self.ctx.request_repaint();
        Ok(())
    }

    pub fn stop_wallpaper(&mut self) {
        self.stop_worker_sync();
        self.desired = None;
        self.failures = 0;
        self.retry_at = None;
        self.last_error = None;
        self.manual_pause = false;
        self.phase = ServicePhase::Stopped;
        self.ctx.request_repaint();
    }

    pub fn shutdown(&mut self) {
        self.stop_worker_sync();
        self.desired = None;
        self.phase = ServicePhase::Stopped;
        self.retry_at = None;
    }

    pub fn set_manual_pause(&mut self, paused: bool) {
        self.manual_pause = paused;
        let control = if paused {
            ControlMessage::Pause
        } else {
            ControlMessage::Resume
        };
        if let Some(error) = self.try_send(&control) {
            self.last_error = Some(error.clone());
            logging::log(format!("GUI: {error}"));
            self.fail_active(error);
        }
        self.ctx.request_repaint();
    }

    pub fn toggle_manual_pause(&mut self) {
        let target = !self.manual_pause;
        self.set_manual_pause(target);
    }

    fn handle_event(&mut self, event: ServiceEvent) {
        match event {
            ServiceEvent::Accepted {
                generation,
                kind,
                result,
            } => {
                if !self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.generation == generation)
                {
                    return;
                }
                let connection = match result {
                    Ok(connection) => connection,
                    Err(error) => {
                        self.fail_active(format!(
                            "не удалось подключиться к каналу worker: {error}"
                        ));
                        return;
                    }
                };
                match kind {
                    ServicePipeKind::Commands => {
                        if self.writer.is_none() {
                            self.writer = Some(connection);
                        }
                    }
                    ServicePipeKind::Status => {
                        if !self.status_connected {
                            spawn_worker_reader(
                                connection,
                                generation,
                                self.event_tx.clone(),
                                self.ctx.clone(),
                            );
                            self.status_connected = true;
                        }
                    }
                }
                self.maybe_mark_connected();
            }
            ServiceEvent::Message {
                generation,
                message,
            } => {
                if !self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.generation == generation)
                {
                    return;
                }
                match message {
                    WorkerMessage::Hello { pid, source, .. } => {
                        logging::log(format!("GUI: worker hello pid={pid} source={source}"));
                    }
                    WorkerMessage::Status {
                        state,
                        reasons,
                        active_ms,
                        frames_rendered,
                        frames_decoded,
                        frames_dropped,
                        last_pts_ms,
                        decoder_open,
                        layer_attached,
                        layer_restarts,
                        gpu_restarts,
                        loop_restarts,
                    } => {
                        self.status = Some(WorkerStatus {
                            state,
                            reasons,
                            active_ms,
                            frames_rendered,
                            frames_decoded,
                            frames_dropped,
                            last_pts_ms,
                            decoder_open,
                            layer_attached,
                            layer_restarts,
                            gpu_restarts,
                            loop_restarts,
                        });
                    }
                    WorkerMessage::Error { message } => {
                        logging::log(format!("GUI: ошибка worker: {message}"));
                        self.last_error = Some(message);
                    }
                    WorkerMessage::Bye { .. } => {}
                }
            }
            ServiceEvent::Disconnected { generation } => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.generation == generation)
                {
                    self.disconnected_at = Some(Instant::now());
                }
            }
        }
    }

    /// Drives worker supervision from the egui update loop. All waits are
    /// non-blocking; IPC reader threads wake the UI through `ctx.request_repaint`.
    pub fn poll(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            self.handle_event(event);
        }
        if self.phase == ServicePhase::Stopped {
            return;
        }
        let exit = match self.active.as_mut() {
            Some(active) => match active.child.try_wait() {
                Ok(Some(status)) => Some(Ok(status)),
                Ok(None) => None,
                Err(error) => Some(Err(error.to_string())),
            },
            None => None,
        };
        if let Some(exit) = exit {
            let reason = match exit {
                Ok(status) => format!(
                    "worker неожиданно завершился ({})",
                    exit_description(&status)
                ),
                Err(error) => format!("ошибка ожидания worker: {error}"),
            };
            self.fail_active(reason);
            return;
        }
        if self
            .accepting_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.fail_active("worker не подключился за 8 с".into());
            return;
        }
        if self
            .disconnected_at
            .is_some_and(|time| time.elapsed() >= DISCONNECT_GRACE)
        {
            self.fail_active("канал worker неожиданно закрылся".into());
            return;
        }
        if self.active.is_none()
            && self.desired.is_some()
            && self.phase == ServicePhase::Retrying
            && self.retry_at.is_some_and(|time| Instant::now() >= time)
        {
            self.retry_at = None;
            if let Err(error) = self.spawn_attempt() {
                let message = format!("не удалось перезапустить worker: {error:#}");
                logging::log(format!("GUI: {message}"));
                self.last_error = Some(message);
                self.phase = ServicePhase::Error;
                self.ctx.request_repaint();
            }
        }
    }
}

impl Drop for WallpaperService {
    fn drop(&mut self) {
        self.stop_worker_sync();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> Profile {
        Profile {
            id: "p1".into(),
            name: "Test".into(),
            source: PathBuf::from(r"C:\Медиа\clip.mp4"),
            style: AsciiStyle::default(),
            target_fps: 30,
        }
    }

    #[test]
    fn worker_args_carry_source_style_and_pause_flags() {
        let profile = profile();
        let mut settings = AppSettings::default();
        settings.pause.display_off = false;
        settings.pause.session_lock = true;
        let launch = WorkerLaunch::from_profile(&profile, &settings);
        let args = launch.args(r"\\.\pipe\ASCIIfy.Test");
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--source", r"C:\Медиа\clip.mp4"])
        );
        assert!(args.iter().any(|arg| arg == "--no-auto-display"));
        assert!(!args.iter().any(|arg| arg == "--no-auto-session"));
        assert!(args.windows(2).any(|pair| pair == ["--glyphs", "ascii"]));
        assert!(args.windows(2).any(|pair| pair == ["--fps", "30"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--gif-cache-mib", "32"])
        );
        for key in ["--symbols-json", "--interaction-json"] {
            let value = &args[args.iter().position(|v| v == key).unwrap() + 1];
            assert!(
                serde_json::from_str::<serde_json::Value>(value)
                    .unwrap()
                    .is_object()
            );
        }
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--ipc-pipe", r"\\.\pipe\ASCIIfy.Test"])
        );
    }

    #[test]
    fn hex_formatting_is_compact() {
        assert_eq!(hex([0, 15, 255]), "#000FFF");
    }
}
