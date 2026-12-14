//! Sistemi esterni: git, consumo degli agenti, layout salvato su disco, programmi installati,
//! immagini e diagrammi dell'anteprima Markdown, richieste dell'API explorer.

pub mod api_client;
pub mod git;
pub mod md_assets;
pub mod persist;
pub mod programs;
pub mod ssh;
pub mod usage;
pub mod wisp;
