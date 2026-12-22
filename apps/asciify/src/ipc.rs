//! Local JSON-lines protocol over a Windows named pipe. Frames never travel
//! through IPC: only small commands and playback status snapshots do.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::io::{AsRawHandle, FromRawHandle, RawHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::core::PCWSTR;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Pause,
    Resume,
    Toggle,
    Shutdown,
    RequestStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerMessage {
    Hello {
        protocol: u32,
        pid: u32,
        source: String,
    },
    Status {
        state: String,
        reasons: Vec<String>,
        active_ms: u64,
        frames_rendered: u64,
        frames_decoded: u64,
        frames_dropped: u64,
        last_pts_ms: u64,
        decoder_open: bool,
        layer_attached: bool,
        layer_restarts: u32,
        gpu_restarts: u32,
        loop_restarts: u32,
    },
    Error {
        message: String,
    },
    Bye {
        reason: String,
        active_ms: u64,
        frames_rendered: u64,
    },
}

pub const PROTOCOL_VERSION: u32 = 1;

pub fn write_message<T: Serialize>(file: &mut File, message: &T) -> Result<()> {
    let mut line = serde_json::to_vec(message).context("could not serialize IPC message")?;
    line.push(b'\n');
    let trace = std::env::var_os("ASCIIFY_IPC_TRACE").is_some();
    if trace {
        eprintln!(
            "[ipc-trace] write begin bytes={} thread={:?}",
            line.len(),
            std::thread::current().name()
        );
    }
    file.write_all(&line)
        .context("could not write named-pipe message")?;
    file.flush().context("could not flush named-pipe message")?;
    if trace {
        eprintln!(
            "[ipc-trace] write complete thread={:?}",
            std::thread::current().name()
        );
    }
    Ok(())
}

pub fn parse_control(line: &str) -> Result<ControlMessage> {
    serde_json::from_str(line).context("invalid controller command")
}

pub fn parse_worker_message(line: &str) -> Result<WorkerMessage> {
    serde_json::from_str(line).context("invalid worker message")
}

pub fn pipe_name(controller_pid: u32, generation: u64) -> String {
    format!(r"\\.\pipe\ASCIIfy.Worker.{controller_pid}.{generation}")
}

/// ASCIIfy uses two unidirectional pipe instances per worker generation.
/// Blocking ReadFile/WriteFile on duplicated handles of one synchronous
/// Windows pipe can serialize against each other; separate command and status
/// pipes keep a pending reader on one from stalling writes on the other.
pub fn command_pipe_name(base: &str) -> String {
    format!("{base}.commands")
}

pub fn status_pipe_name(base: &str) -> String {
    format!("{base}.status")
}

/// Creates the single server instance for one worker generation. The returned
/// file owns the pipe handle and is used by the accept thread.
pub fn create_pipe_server(name: &str) -> Result<File> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(wide.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            1,
            64 * 1024,
            64 * 1024,
            0,
            None,
        )
    };
    if handle.is_invalid() {
        bail!(
            "CreateNamedPipeW({name}) failed: {}",
            std::io::Error::last_os_error()
        );
    }
    // SAFETY: CreateNamedPipeW returned a valid owned handle on success.
    Ok(unsafe { File::from_raw_handle(handle.0 as RawHandle) })
}

/// Blocks until the worker connects. A client may already have connected
/// between CreateNamedPipeW and ConnectNamedPipe; that is reported as
/// ERROR_PIPE_CONNECTED and is a successful accept.
pub fn accept_pipe(server: File) -> Result<File> {
    let handle = HANDLE(server.as_raw_handle());
    match unsafe { ConnectNamedPipe(handle, None) } {
        Ok(()) => Ok(server),
        Err(error) => {
            let win32 = (error.code().0 as u32) & 0xFFFF;
            if win32 == ERROR_PIPE_CONNECTED.0 {
                Ok(server)
            } else {
                Err(error).context("ConnectNamedPipe failed")
            }
        }
    }
}

/// Client side of the worker connection. The server is created before the
/// worker process is spawned, but we still retry briefly to tolerate startup
/// scheduling races.
pub fn connect_pipe(name: &str, timeout: Duration) -> Result<File> {
    let deadline = Instant::now() + timeout;
    loop {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(file) => return Ok(file),
            Err(error) => {
                if Instant::now() >= deadline {
                    return Err(error)
                        .with_context(|| format!("could not connect to named pipe {name}"));
                }
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::thread;

    #[test]
    fn named_pipe_delivers_several_messages_in_one_direction() {
        let name = format!(
            r"\\.\pipe\ASCIIfy.Test.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let server = create_pipe_server(&name).unwrap();
        let accept = thread::spawn(move || accept_pipe(server).unwrap());
        let mut client = connect_pipe(&name, Duration::from_secs(2)).unwrap();
        let server = accept.join().unwrap();
        let reader = thread::spawn(move || {
            let mut lines = Vec::new();
            for line in BufReader::new(server).lines() {
                lines.push(line.unwrap());
            }
            lines
        });
        write_message(
            &mut client,
            &WorkerMessage::Hello {
                protocol: PROTOCOL_VERSION,
                pid: 1,
                source: "x".into(),
            },
        )
        .unwrap();
        write_message(
            &mut client,
            &WorkerMessage::Status {
                state: "running".into(),
                reasons: Vec::new(),
                active_ms: 0,
                frames_rendered: 1,
                frames_decoded: 1,
                frames_dropped: 0,
                last_pts_ms: 0,
                decoder_open: true,
                layer_attached: true,
                layer_restarts: 0,
                gpu_restarts: 0,
                loop_restarts: 0,
            },
        )
        .unwrap();
        drop(client);
        let lines = reader.join().unwrap();
        assert_eq!(lines.len(), 2);
        assert!(matches!(
            parse_worker_message(&lines[0]).unwrap(),
            WorkerMessage::Hello { .. }
        ));
        assert!(matches!(
            parse_worker_message(&lines[1]).unwrap(),
            WorkerMessage::Status { .. }
        ));
    }

    #[test]
    fn two_unidirectional_pipes_do_not_block_each_other() {
        let name = format!(
            r"\\.\pipe\ASCIIfy.Test.DuplexPairs.{}.{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let commands_name = command_pipe_name(&name);
        let status_name = status_pipe_name(&name);
        let commands_server = create_pipe_server(&commands_name).unwrap();
        let status_server = create_pipe_server(&status_name).unwrap();
        let command_accept = thread::spawn(move || accept_pipe(commands_server).unwrap());
        let status_accept = thread::spawn(move || accept_pipe(status_server).unwrap());
        let commands_client = connect_pipe(&commands_name, Duration::from_secs(2)).unwrap();
        let mut status_client = connect_pipe(&status_name, Duration::from_secs(2)).unwrap();
        let commands_server = command_accept.join().unwrap();
        let status_server = status_accept.join().unwrap();
        let mut commands_server = commands_server;
        let status_reader = thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(status_server).read_line(&mut line).unwrap();
            line
        });
        let command_reader = thread::spawn(move || {
            let mut line = String::new();
            BufReader::new(commands_client.try_clone().unwrap())
                .read_line(&mut line)
                .unwrap();
            line
        });
        // Both readers are now blocked waiting. Writes on the opposite pipe
        // must still complete: this is exactly the deadlock that a single
        // synchronous duplex pipe could hit with duplicated handles.
        write_message(
            &mut status_client,
            &WorkerMessage::Hello {
                protocol: PROTOCOL_VERSION,
                pid: 1,
                source: "x".into(),
            },
        )
        .unwrap();
        write_message(&mut commands_server, &ControlMessage::Pause).unwrap();
        let status_line = status_reader.join().unwrap();
        let command_line = command_reader.join().unwrap();
        assert!(matches!(
            parse_worker_message(status_line.trim()).unwrap(),
            WorkerMessage::Hello { .. }
        ));
        assert!(matches!(
            parse_control(command_line.trim()).unwrap(),
            ControlMessage::Pause
        ));
    }
}
