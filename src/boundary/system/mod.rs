//! Sistemi esterni: git, consumo degli agenti, layout salvato su disco, programmi installati,
//! immagini e diagrammi dell'anteprima Markdown, richieste dell'API explorer.

pub mod agent_chat;
pub mod api_client;
pub mod chat_drafts;
pub mod chat_store;
pub mod claude_plan;
pub mod conn_import;
pub mod constraints;
pub mod file_ops;
pub mod fswatch;
pub mod git;
pub mod index;
pub mod integrations;
pub mod material;
pub mod md_assets;
pub mod pane_processes;
pub mod persist;
pub mod project_agents;
pub mod programs;
pub mod prompt_drafts;
pub mod prompt_history;
pub mod prompt_quota;
pub mod prose;
pub mod session_facts;
pub mod session_groups;
pub mod sessions;
pub mod snippets;
pub mod spell;
pub mod sql;
pub mod ssh;
pub mod subagents;
pub mod trust;
pub mod update;
pub mod upload;
pub mod usage;
pub mod wisp;
