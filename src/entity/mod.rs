//! **Entity**: il dominio di spritzer, indipendente dalla piattaforma.
//!
//! Qui vivono i dati e le regole che non dipendono da come vengono mostrati né da dove
//! girano: albero degli split, temi, configurazione, keymap, stato VT dei terminali
//! (libghostty-vt, portabile), buffer di testo ed evidenziazione, albero dei file.
//!
//! Regola: nessun modulo di questo livello usa `windows`, `webview2_com` o
//! `crate::boundary`/`crate::control`. Lo verifica `scripts/check-layers.ps1`.

pub mod agent_env;
pub mod anim;
pub mod chat;
pub mod chrome;
pub mod cli_launch;
pub mod config;
pub mod conn_import;
pub mod conn_transfer;
pub mod console;
pub mod doc_tabs;
pub mod drop_paths;
pub mod file_ops;
pub mod file_tree;
pub mod geom;
pub mod guide;
pub mod http_file;
pub mod i18n;
pub mod image_view;
pub mod index;
pub mod integrations;
pub mod keymap;
pub mod keys;
pub mod layout;
pub mod nli;
pub mod onboarding;
pub mod pdf_view;
pub mod prompt;
pub mod prompt_cache;
pub mod prompt_glossary;
pub mod prompt_unsaved;
pub mod sandbox;
pub mod session_groups;
pub mod smallmonk;
pub mod soap;
pub mod sql;
pub mod sql_assist;
pub mod sql_catalog;
pub mod sql_objects;
pub mod sql_oracle;
pub mod sql_script;
pub mod sql_sessions;
pub mod sql_table_info;
pub mod sql_trace;
pub mod sql_view;
pub mod ssh;
pub mod ssh_upload;
pub mod style;
pub mod subagent;
pub mod term;
pub mod text;
pub mod theme;
pub mod titlebar;
pub mod trust;
pub mod tokens;
pub mod update;
pub mod upload;
pub mod workdoc;
pub mod workspace_settings;
