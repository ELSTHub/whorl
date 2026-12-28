//! Unified `Whorl` executable entry point.

#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

//!
//! * `Whorl` with no arguments starts the desktop application (default).
//! * `Whorl CLI <command> [args...]` runs the backend CLI (`Whorl CLI list`,
//!   `Whorl CLI serve --port 52800`, `Whorl CLI --help`, ...).
//! * Desktop mode starts the embedded backend by re-launching this same
//!   executable in CLI mode (`Whorl CLI serve --ipc <endpoint>`); no separate
//!   sidecar binary is needed.

fn main() {
    let args: Vec<String> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let code = whorl_desktop_lib::run_unified(&args);
    if code != 0 {
        std::process::exit(code);
    }
}
