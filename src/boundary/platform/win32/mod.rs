//! Adattatore Windows: finestra Win32, Direct2D/DirectWrite, ConPTY, WebView2, suoni.

pub mod browser;
pub mod capture;
pub mod child;
pub mod clipboard;
pub mod conn_registry;
pub mod conpty;
pub mod dpapi;
mod confirm;
mod frame;
pub mod http;
pub mod os;
pub mod pdf;
mod prompt;
pub mod render;
pub mod sandbox;
pub mod secrets;
pub mod sound;
mod stall;
pub mod watch;
pub mod window;
