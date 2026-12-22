#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod console;
mod controller;
mod export;
mod gif_cache;
mod gui;
mod interaction;
mod ipc;
mod logging;
mod preview;
mod service;
mod storage;
mod symbols;
mod tray;
mod worker;

use anyhow::{Result, bail};

fn print_help() {
    println!("ASCIIfy {} — живые ASCII-обои", env!("CARGO_PKG_VERSION"));
    println!();
    println!("Usage:");
    println!("  asciify [--autostart]                 graphical controller and settings window");
    println!("  asciify controller --source <file> [worker options] [--no-stdin]");
    println!("  asciify worker --source <file> [options]");
    println!();
    println!("GUI:");
    println!("  No arguments opens the egui settings window. --autostart starts hidden in");
    println!("  the tray when an active profile exists. The tray menu has Open, Pause and");
    println!("  Exit; closing the window hides it to tray. Default hotkey: Ctrl+Alt+Shift+P.");
    println!();
    println!("Controller:");
    println!("  Owns the single-instance guard, launches the worker over a named pipe and");
    println!("  restarts it up to 3 times with backoff after a failure. Stdin commands are");
    println!("  forwarded to the worker: pause | resume | toggle | status | quit.");
    println!();
    println!("Sources:");
    println!("  .jpg / .jpeg / .png / .webp  static image");
    println!("  .gif                          animated GIF with streaming disposal");
    println!("  .mp4 / .m4v / .mov            H.264 via Windows Media Foundation");
    println!();
    println!("Worker options:");
    println!("  --duration <sec>              active playback time; omit to run until 'quit'");
    println!("  --fps <1..=120>               target display rate (default 30)");
    println!("  --columns <16..=400>          ASCII grid density (default 160)");
    println!("  --zoom <25..=400>             image scale in percent (default 100)");
    println!("  --offset-x, --offset-y <-100..=100>  image position in percent");
    println!("  --fit stretch|fill|fit        image placement (default stretch)");
    println!("  --gif-cache-mib <0..=256>     GIF ASCII cache limit (default 32, 0 disables)");
    println!("  --symbols-json <json>         symbol settings object");
    println!("  --interaction-json <json>     mouse and system-audio effects");
    println!("  --glyphs ascii|blocks|braille glyph set (default ascii)");
    println!("  --color original|mono|tint    glyph colour mode (default original)");
    println!("  --background <#RRGGBB>        background colour (default #000000)");
    println!("  --foreground <#RRGGBB>        glyph colour for mono/tint (default #FFFFFF)");
    println!("  --tint-strength <0..=1>       tint blend (default 0.65)");
    println!("  --contrast <0.25..=3>         luminance contrast (default 1.0)");
    println!("  --gamma <0.2..=2>             luminance gamma (default 0.55)");
    println!("  --snapshot <file.ppm>         save the first rendered frame offscreen");
    println!("  --pause-after <sec> --pause-for <sec>  automated manual-hold test");
    println!("  --no-stdin                    do not read interactive commands");
    println!("  --no-auto-pause               disable fullscreen/session/power automatic holds");
    println!("  --no-auto-fullscreen         disable only fullscreen auto-pause");
    println!("  --no-auto-session            disable only lock/session auto-pause");
    println!("  --no-auto-suspend            disable only sleep/suspend auto-pause");
    println!("  --no-auto-display            disable only display-off auto-pause");
    println!("  --simulate-auto               synthetic HoldSet test (not real Windows events)");
    println!(
        "  --simulate-gpu-loss-after <sec>  diagnostic: destroy wgpu device and exercise rebuild"
    );
    println!("  --ipc-pipe <name>             internal: controller/worker named pipe");
    println!();
    println!("Interactive commands: pause | resume | toggle | status | quit");
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Keep the installed GUI and its children console-free. CLI invocations
    // may reuse an existing terminal. Never allocate a new console.
    if matches!(
        args.first().map(String::as_str),
        Some("worker" | "controller" | "-h" | "--help")
    ) && !args.iter().any(|arg| arg == "--ipc-pipe")
    {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    match args.first().map(String::as_str) {
        Some("worker") => {
            if args.iter().any(|arg| arg == "--help" || arg == "-h") {
                print_help();
                Ok(())
            } else {
                worker::run(&args[1..])
            }
        }
        Some("controller") => {
            if args.iter().any(|arg| arg == "--help" || arg == "-h") {
                print_help();
                Ok(())
            } else {
                controller::run(&args[1..])
            }
        }
        Some("--help" | "-h") => {
            print_help();
            Ok(())
        }
        None | Some("--autostart") => gui::run(&args).inspect_err(|error| {
            logging::log(format!("GUI: ошибка запуска: {error:#}"));
        }),
        Some(other) => bail!("unknown command '{other}'; run 'asciify --help'"),
    }
}
