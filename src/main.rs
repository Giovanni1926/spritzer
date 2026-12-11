#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod sound;
mod theme;
mod usage;
mod statusline;
mod workspace;
mod ui;
mod explorer;
mod git;
mod persist;
mod pty;
#[allow(dead_code)]
mod layout;
#[allow(dead_code)]
mod render;
#[allow(dead_code)]
mod term;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version") => println!("spritzer {}", env!("CARGO_PKG_VERSION")),
        // Bridge statusLine di Claude Code (src/statusline.rs): JSON su stdin, nessuna finestra.
        Some(statusline::SUBCOMMAND) => statusline::run(),
        _ => {
            if let Err(e) = app::run() {
                fatal(&e.message());
            }
        }
    }
}

fn fatal(msg: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    let text: Vec<u16> = format!("{msg}\0").encode_utf16().collect();
    unsafe {
        MessageBoxW(None, windows::core::PCWSTR(text.as_ptr()), windows::core::w!("spritzer"), MB_OK | MB_ICONERROR);
    }
    std::process::exit(1);
}
