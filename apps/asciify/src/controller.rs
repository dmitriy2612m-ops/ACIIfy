use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command as ProcessCommand, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use asciify_win::SingleInstance;

use crate::ipc::{
    self, ControlMessage, WorkerMessage, command_pipe_name, parse_worker_message, pipe_name,
    status_pipe_name, write_message,
};

const SINGLE_INSTANCE_NAME: &str = "Local\\ASCIIfy.Controller.v1";
const MAX_RESTARTS: u32 = 3;
const BASE_BACKOFF: Duration = Duration::from_millis(250);
const MAX_BACKOFF: Duration = Duration::from_secs(2);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(8);
const STABLE_WORKER_UPTIME: Duration = Duration::from_secs(30);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct ControllerOptions {
    worker_args: Vec<String>,
    source: PathBuf,
    use_stdin: bool,
}

fn parse_options(args: &[String]) -> Result<ControllerOptions> {
    if args.windows(2).any(|pair| pair[0] == "--ipc-pipe") {
        bail!("--ipc-pipe is reserved for the controller/worker transport");
    }
    let source = args
        .windows(2)
        .find(|pair| pair[0] == "--source")
        .map(|pair| PathBuf::from(&pair[1]))
        .context("controller requires --source <file>")?;
    let use_stdin = !args.iter().any(|arg| arg == "--no-stdin");
    let worker_args = args
        .iter()
        .filter(|arg| arg.as_str() != "--no-stdin")
        .cloned()
        .collect();
    Ok(ControllerOptions {
        worker_args,
        source,
        use_stdin,
    })
}

#[derive(Debug)]
enum UserInput {
    Pause,
    Resume,
    Toggle,
    Quit,
    Status,
    Unknown(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PipeKind {
    Commands,
    Status,
}

enum AppEvent {
    Input(UserInput),
    Accepted {
        generation: u64,
        kind: PipeKind,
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

fn spawn_input_reader(sender: Sender<AppEvent>) {
    thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            let input = match line.trim().to_ascii_lowercase().as_str() {
                "pause" | "p" => UserInput::Pause,
                "resume" | "r" => UserInput::Resume,
                "toggle" | "t" => UserInput::Toggle,
                "status" | "s" => UserInput::Status,
                "quit" | "q" | "exit" => UserInput::Quit,
                other => UserInput::Unknown(other.to_string()),
            };
            if sender.send(AppEvent::Input(input)).is_err() {
                break;
            }
        }
    });
}

fn spawn_worker_reader(file: File, generation: u64, sender: Sender<AppEvent>) {
    thread::spawn(move || {
        let trace = std::env::var_os("ASCIIFY_IPC_TRACE").is_some();
        let reader = BufReader::new(file);
        if trace {
            eprintln!("[ipc-trace] controller reader loop start generation={generation}");
        }
        for line in reader.lines() {
            let line = match line {
                Ok(line) => line,
                Err(error) => {
                    println!("[controller] worker IPC read ended: {error}");
                    break;
                }
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trace {
                eprintln!(
                    "[ipc-trace] controller reader got line len={}",
                    trimmed.len()
                );
            }
            match parse_worker_message(trimmed) {
                Ok(message) => {
                    if sender
                        .send(AppEvent::Message {
                            generation,
                            message,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                Err(error) => {
                    println!("[controller] invalid worker IPC message: {error:#}");
                }
            }
        }
        if trace {
            eprintln!("[ipc-trace] controller reader loop ended generation={generation}");
        }
        let _ = sender.send(AppEvent::Disconnected { generation });
    });
}

struct ActiveChild {
    child: Child,
    generation: u64,
    pipe: String,
    started: Instant,
}

fn terminate_child(child: &mut Child) -> ExitStatus {
    if let Ok(Some(status)) = child.try_wait() {
        return status;
    }
    let _ = child.kill();
    child.wait().unwrap_or_else(|_| {
        // Child::wait only fails if the handle is invalid; in that case there
        // is no useful exit status to propagate, and cleanup must continue.
        ExitStatus::default()
    })
}

struct Controller {
    options: ControllerOptions,
    event_tx: Sender<AppEvent>,
    event_rx: Receiver<AppEvent>,
    active: Option<ActiveChild>,
    writer: Option<File>,
    status_connected: bool,
    connected: bool,
    pending_controls: VecDeque<ControlMessage>,
    generation: u64,
    failures: u32,
    accepting_deadline: Option<Instant>,
    backoff_until: Option<Instant>,
    disconnected_at: Option<Instant>,
    shutting_down: bool,
    shutdown_sent: bool,
    shutdown_deadline: Option<Instant>,
    latest_status: Option<WorkerMessage>,
    finished: bool,
}

impl Controller {
    fn start_worker(&mut self) -> Result<()> {
        self.generation += 1;
        let generation = self.generation;
        let pipe = pipe_name(std::process::id(), generation);
        let command_pipe = command_pipe_name(&pipe);
        let status_pipe = status_pipe_name(&pipe);
        let command_server = ipc::create_pipe_server(&command_pipe)
            .with_context(|| format!("could not create command pipe {command_pipe}"))?;
        let status_server = ipc::create_pipe_server(&status_pipe)
            .with_context(|| format!("could not create status pipe {status_pipe}"))?;
        for (kind, server, thread_name) in [
            (
                PipeKind::Commands,
                command_server,
                "asciify-commands-accept",
            ),
            (PipeKind::Status, status_server, "asciify-status-accept"),
        ] {
            let event_tx = self.event_tx.clone();
            thread::Builder::new()
                .name(thread_name.into())
                .spawn(move || {
                    let result = ipc::accept_pipe(server).map_err(|error| format!("{error:#}"));
                    let _ = event_tx.send(AppEvent::Accepted {
                        generation,
                        kind,
                        result,
                    });
                })
                .context("could not spawn pipe accept thread")?;
        }

        let executable = std::env::current_exe().context("could not locate asciify executable")?;
        let mut args = vec!["worker".to_string()];
        args.extend(self.options.worker_args.iter().cloned());
        args.push("--no-stdin".into());
        args.push("--ipc-pipe".into());
        args.push(pipe.clone());
        let child = ProcessCommand::new(&executable)
            .args(&args)
            .stdin(Stdio::null())
            .spawn()
            .with_context(|| format!("could not spawn worker {}", executable.display()))?;
        println!(
            "[controller] worker started pid={} generation={} attempt={}",
            child.id(),
            generation,
            self.failures + 1
        );
        self.active = Some(ActiveChild {
            child,
            generation,
            pipe,
            started: Instant::now(),
        });
        self.accepting_deadline = Some(Instant::now() + STARTUP_TIMEOUT);
        self.backoff_until = None;
        self.latest_status = None;
        self.writer = None;
        self.status_connected = false;
        self.connected = false;
        self.disconnected_at = None;
        Ok(())
    }

    fn send_control(&mut self, control: ControlMessage) -> Result<bool> {
        let Some(writer) = self.writer.as_mut() else {
            return Ok(false);
        };
        match write_message(writer, &control) {
            Ok(()) => Ok(true),
            Err(error) => {
                println!("[controller] IPC write failed: {error:#}");
                self.fail_active("IPC write failed")?;
                Ok(false)
            }
        }
    }

    fn current_failure_backoff(&self) -> Duration {
        let shift = self.failures.saturating_sub(1).min(4);
        BASE_BACKOFF.saturating_mul(1u32 << shift).min(MAX_BACKOFF)
    }

    /// Stops the active worker (if any), counts one failure, and either schedules
    /// a bounded retry or returns an error after the restart budget is spent.
    fn fail_active(&mut self, reason: &str) -> Result<()> {
        self.writer = None;
        self.latest_status = None;
        self.accepting_deadline = None;
        self.status_connected = false;
        self.connected = false;
        self.disconnected_at = None;
        self.pending_controls.clear();
        let Some(mut active) = self.active.take() else {
            return Ok(());
        };
        let uptime = active.started.elapsed();
        let status = terminate_child(&mut active.child);
        if self.shutting_down {
            return Ok(());
        }
        if uptime >= STABLE_WORKER_UPTIME {
            self.failures = 0;
        }
        self.failures += 1;
        println!(
            "[controller] worker stopped generation={} reason=\"{}\" uptime={:.2}s exit_code={:?} consecutive_failures={}",
            active.generation,
            reason,
            uptime.as_secs_f64(),
            status.code(),
            self.failures
        );
        if self.failures > MAX_RESTARTS {
            println!(
                "[controller] restart limit reached: initial attempt plus {} restarts failed",
                MAX_RESTARTS
            );
            return Err(anyhow!(
                "worker repeatedly failed ({reason}); restart limit of {MAX_RESTARTS} retries reached"
            ));
        }
        let delay = self.current_failure_backoff();
        self.backoff_until = Some(Instant::now() + delay);
        println!(
            "[controller] restart scheduled in {} ms (attempt {} of {})",
            delay.as_millis(),
            self.failures + 1,
            MAX_RESTARTS + 1
        );
        Ok(())
    }

    fn request_shutdown(&mut self) -> Result<()> {
        if self.shutting_down {
            return Ok(());
        }
        println!("[controller] shutdown requested");
        self.shutting_down = true;
        self.shutdown_sent = false;
        self.backoff_until = None;
        self.pending_controls.clear();
        if self.active.is_none() {
            self.finished = true;
            return Ok(());
        }
        self.shutdown_deadline = Some(Instant::now() + SHUTDOWN_TIMEOUT);
        if self.writer.is_some() && self.send_control(ControlMessage::Shutdown)? {
            self.shutdown_sent = true;
        }
        Ok(())
    }

    fn handle_input(&mut self, input: UserInput) -> Result<()> {
        match input {
            UserInput::Quit => self.request_shutdown(),
            UserInput::Pause => self.queue_or_send(ControlMessage::Pause, "pause"),
            UserInput::Resume => self.queue_or_send(ControlMessage::Resume, "resume"),
            UserInput::Toggle => self.queue_or_send(ControlMessage::Toggle, "toggle"),
            UserInput::Status => {
                let control = ControlMessage::RequestStatus;
                if self.writer.is_some() {
                    let _ = self.send_control(control)?;
                } else if let Some(WorkerMessage::Status { .. }) = &self.latest_status {
                    // No live worker: the last status was already printed.
                }
                Ok(())
            }
            UserInput::Unknown(command) => {
                println!(
                    "[controller] unknown command '{command}'; use pause | resume | toggle | status | quit"
                );
                Ok(())
            }
        }
    }

    fn queue_or_send(&mut self, control: ControlMessage, label: &str) -> Result<()> {
        if self.shutting_down {
            return Ok(());
        }
        if self.writer.is_some() {
            if self.send_control(control)? {
                println!("[controller] -> {label}");
            }
        } else {
            println!("[controller] command '{label}' queued until worker is connected");
            self.pending_controls.push_back(control);
        }
        Ok(())
    }

    fn handle_accepted(
        &mut self,
        generation: u64,
        kind: PipeKind,
        result: std::result::Result<File, String>,
    ) -> Result<()> {
        let matches_active = self
            .active
            .as_ref()
            .is_some_and(|active| active.generation == generation);
        if !matches_active {
            return Ok(());
        }
        let connection = match result {
            Ok(connection) => connection,
            Err(error) => {
                println!("[controller] worker IPC accept failed pipe={kind:?}: {error}");
                return self.fail_active("named-pipe accept failed");
            }
        };

        match kind {
            PipeKind::Commands => {
                if self.writer.is_some() {
                    println!(
                        "[controller] duplicate command connection for generation {generation}"
                    );
                    return Ok(());
                }
                self.writer = Some(connection);
                println!("[controller] worker connected commands generation={generation}");
            }
            PipeKind::Status => {
                if self.status_connected {
                    println!(
                        "[controller] duplicate status connection for generation {generation}"
                    );
                    return Ok(());
                }
                spawn_worker_reader(connection, generation, self.event_tx.clone());
                self.status_connected = true;
                println!("[controller] worker connected status generation={generation}");
            }
        }
        self.maybe_mark_connected()
    }

    fn maybe_mark_connected(&mut self) -> Result<()> {
        if self.connected || self.writer.is_none() || !self.status_connected {
            return Ok(());
        }
        self.connected = true;
        self.accepting_deadline = None;
        self.latest_status = None;
        let pipe = self
            .active
            .as_ref()
            .map(|active| active.pipe.clone())
            .unwrap_or_default();
        let generation = self.generation;
        println!("[controller] worker connected generation={generation} pipe={pipe}");
        if self.shutting_down {
            if self.send_control(ControlMessage::Shutdown)? {
                self.shutdown_sent = true;
                self.shutdown_deadline = Some(Instant::now() + SHUTDOWN_TIMEOUT);
            }
        } else {
            while let Some(control) = self.pending_controls.pop_front() {
                if !self.send_control(control)? {
                    break;
                }
            }
        }
        Ok(())
    }

    fn handle_message(&mut self, generation: u64, message: WorkerMessage) {
        if self
            .active
            .as_ref()
            .is_none_or(|active| active.generation != generation)
        {
            return;
        }
        match &message {
            WorkerMessage::Hello {
                protocol,
                pid,
                source,
            } => {
                if *protocol != ipc::PROTOCOL_VERSION {
                    println!(
                        "[controller] unsupported worker protocol {protocol}; expected {}",
                        ipc::PROTOCOL_VERSION
                    );
                }
                println!("[controller] worker hello pid={pid} source={source}");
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
                let reasons = if reasons.is_empty() {
                    "none".to_string()
                } else {
                    reasons.join(",")
                };
                println!(
                    "[controller] status state={state} reasons={reasons} active_ms={active_ms} frames={frames_rendered} decoded={frames_decoded} dropped={frames_dropped} last_pts={last_pts_ms}ms decoder_open={decoder_open} layer_attached={layer_attached} layer_restarts={layer_restarts} gpu_restarts={gpu_restarts} loop_restarts={loop_restarts}"
                );
            }
            WorkerMessage::Error { message } => {
                println!("[controller] worker error: {message}");
            }
            WorkerMessage::Bye {
                reason,
                active_ms,
                frames_rendered,
            } => {
                println!(
                    "[controller] worker bye reason={reason} active_ms={active_ms} frames={frames_rendered}"
                );
            }
        }
        self.latest_status = Some(message);
    }

    fn handle_event(&mut self, event: AppEvent) -> Result<()> {
        match event {
            AppEvent::Input(input) => self.handle_input(input),
            AppEvent::Accepted {
                generation,
                kind,
                result,
            } => self.handle_accepted(generation, kind, result),
            AppEvent::Message {
                generation,
                message,
            } => {
                self.handle_message(generation, message);
                Ok(())
            }
            AppEvent::Disconnected { generation } => {
                if self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.generation == generation)
                    && !self.shutting_down
                {
                    // A worker that exits cleanly closes its pipe immediately
                    // before its process status becomes observable. Give the
                    // child a short grace period so poll_clock can distinguish
                    // exit code 0 from a genuine channel failure.
                    println!(
                        "[controller] worker IPC channel disconnected generation={generation}; checking worker exit"
                    );
                    self.disconnected_at = Some(Instant::now());
                }
                Ok(())
            }
        }
    }

    /// Checks child exit, startup/shutdown deadlines, and a pending restart.
    /// Returns true when the controller should exit successfully.
    fn poll_clock(&mut self) -> Result<bool> {
        if let Some(active) = self.active.as_mut()
            && let Some(status) = active.child.try_wait().context("worker try_wait failed")?
        {
            if self.shutting_down {
                println!(
                    "[controller] worker exited during shutdown code={:?}",
                    status.code()
                );
                self.active = None;
                self.writer = None;
                self.status_connected = false;
                self.connected = false;
                self.accepting_deadline = None;
                self.latest_status = None;
                return Ok(true);
            }
            if status.success() {
                println!("[controller] worker completed cleanly (exit 0)");
                self.active = None;
                self.writer = None;
                self.status_connected = false;
                self.connected = false;
                self.accepting_deadline = None;
                self.latest_status = None;
                return Ok(true);
            }
            let reason = format!(
                "worker exited with code {}",
                status
                    .code()
                    .map(|code| code.to_string())
                    .unwrap_or_else(|| "unknown".into())
            );
            // fail_active will reap the already-exited child and account the
            // failure with the same bounded restart policy.
            self.fail_active(&reason)?;
        }

        let now = Instant::now();
        if let Some(disconnected_at) = self.disconnected_at
            && now.saturating_duration_since(disconnected_at) >= Duration::from_millis(300)
        {
            self.fail_active("IPC channel disconnected while worker still running")?;
        }
        if self.active.is_some()
            && self
                .accepting_deadline
                .is_some_and(|deadline| now >= deadline)
        {
            println!(
                "[controller] worker did not connect within {} seconds",
                STARTUP_TIMEOUT.as_secs()
            );
            self.fail_active("IPC connection timeout")?;
        }
        if self.shutting_down
            && self.active.is_some()
            && self
                .shutdown_deadline
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            println!("[controller] worker did not stop within shutdown timeout; terminating");
            self.fail_active("shutdown timeout")?;
            return Ok(true);
        }
        if self.shutting_down && self.active.is_none() {
            return Ok(true);
        }
        if self.active.is_none()
            && !self.shutting_down
            && self
                .backoff_until
                .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.backoff_until = None;
            self.start_worker()?;
        }
        Ok(self.finished)
    }

    fn cleanup(&mut self) {
        self.writer = None;
        self.status_connected = false;
        self.connected = false;
        self.disconnected_at = None;
        if let Some(mut active) = self.active.take() {
            let _ = terminate_child(&mut active.child);
            println!(
                "[controller] active worker pid={} terminated during cleanup",
                active.child.id()
            );
        }
    }

    fn run_loop(&mut self) -> Result<()> {
        loop {
            match self.event_rx.recv_timeout(Duration::from_millis(25)) {
                Ok(event) => self.handle_event(event)?,
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {}
            }
            while let Ok(event) = self.event_rx.try_recv() {
                self.handle_event(event)?;
            }
            if self.poll_clock()? {
                println!("[controller] stopped");
                return Ok(());
            }
        }
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let options = parse_options(args)?;
    let _single_instance = match SingleInstance::acquire(SINGLE_INSTANCE_NAME)? {
        Some(guard) => guard,
        None => {
            println!("[controller] ASCIIfy controller is already running");
            return Ok(());
        }
    };
    let (event_tx, event_rx) = mpsc::channel();
    if options.use_stdin {
        spawn_input_reader(event_tx.clone());
        println!(
            "[controller] headless controller; stdin commands: pause | resume | toggle | status | quit"
        );
    } else {
        println!("[controller] headless controller; stdin disabled");
    }
    println!(
        "[controller] pid={} source={} max_restarts={}",
        std::process::id(),
        options.source.display(),
        MAX_RESTARTS
    );
    let mut controller = Controller {
        options,
        event_tx,
        event_rx,
        active: None,
        writer: None,
        status_connected: false,
        connected: false,
        pending_controls: VecDeque::new(),
        generation: 0,
        failures: 0,
        accepting_deadline: None,
        backoff_until: None,
        disconnected_at: None,
        shutting_down: false,
        shutdown_sent: false,
        shutdown_deadline: None,
        latest_status: None,
        finished: false,
    };
    let result = controller
        .start_worker()
        .and_then(|()| controller.run_loop());
    controller.cleanup();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn controller_strips_its_stdin_flag_and_passes_worker_options() {
        let options = parse_options(&args(&[
            "--source",
            "clip.mp4",
            "--columns",
            "120",
            "--no-stdin",
        ]))
        .unwrap();
        assert_eq!(options.source, PathBuf::from("clip.mp4"));
        assert!(!options.use_stdin);
        assert!(!options.worker_args.iter().any(|arg| arg == "--no-stdin"));
        assert!(options.worker_args.iter().any(|arg| arg == "--columns"));
    }

    #[test]
    fn controller_requires_source_and_rejects_reserved_transport_flag() {
        assert!(parse_options(&args(&[])).is_err());
        assert!(parse_options(&args(&["--ipc-pipe", "x"])).is_err());
        assert!(parse_options(&args(&["--source", "x"])).is_ok());
    }

    #[test]
    fn backoff_is_bounded_and_grows() {
        let mut controller = Controller {
            options: ControllerOptions {
                worker_args: Vec::new(),
                source: PathBuf::from("x"),
                use_stdin: false,
            },
            event_tx: mpsc::channel().0,
            event_rx: mpsc::channel().1,
            active: None,
            writer: None,
            status_connected: false,
            connected: false,
            pending_controls: VecDeque::new(),
            generation: 0,
            failures: 1,
            accepting_deadline: None,
            backoff_until: None,
            disconnected_at: None,
            shutting_down: false,
            shutdown_sent: false,
            shutdown_deadline: None,
            latest_status: None,
            finished: false,
        };
        assert_eq!(controller.current_failure_backoff(), BASE_BACKOFF);
        controller.failures = 2;
        assert_eq!(
            controller.current_failure_backoff(),
            BASE_BACKOFF.saturating_mul(2)
        );
        controller.failures = 50;
        assert_eq!(controller.current_failure_backoff(), MAX_BACKOFF);
    }
}
