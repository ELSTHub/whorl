#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(err) = whorl_desktop_lib::run() {
        eprintln!("whorl desktop failed to start: {err}");
        std::process::exit(1);
    }
}
