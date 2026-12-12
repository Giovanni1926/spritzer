//! **Boundary**: tutto ciò che sta al confine con gli attori esterni.
//!
//! - [`ui`]: elementi di interfaccia (intestazioni, menu, launcher, explorer, pannelli) che
//!   disegnano sulla superficie offerta dalla piattaforma.
//! - [`platform`]: adattatori del sistema operativo (finestra, disegno, PTY, browser, suoni).
//!   Oggi solo Windows (`platform::win32`); un port macOS/Linux aggiunge un modulo fratello.
//! - [`system`]: sistemi esterni letti o comandati (git, file di Claude Code/Codex, disco,
//!   programmi installati).
//! - [`cli`]: sottocomandi dell'eseguibile usati da altri programmi (statusLine, hook, MCP).

pub mod cli;
pub mod platform;
pub mod system;
pub mod ui;
