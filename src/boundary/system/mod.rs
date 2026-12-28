//! Sistemi esterni: git, consumo degli agenti, layout salvato su disco, programmi installati,
//! immagini e diagrammi dell'anteprima Markdown, pagine PDF, richieste dell'API explorer.

pub mod agent_chat;
pub mod api_client;
pub mod chat_drafts;
pub mod chat_models;
pub mod chat_store;
pub mod claude_plan;
pub mod conn_import;
pub mod file_ops;
pub mod fswatch;
pub mod git;
pub mod index;
pub mod integrations;
pub mod md_assets;
pub mod pane_processes;
pub mod pdf_assets;
pub mod persist;
pub mod project_agents;
pub mod programs;
pub mod prompt_quota;
pub mod prose;
pub mod session_files;
pub mod session_groups;
pub mod sessions;
pub mod smallmonk;
pub mod spell;
pub mod sql;
pub mod ssh;
pub mod subagents;
pub mod trust;
pub mod update;
pub mod upload;
pub mod usage;
pub mod wisp;
