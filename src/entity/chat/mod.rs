//! Conversazioni con gli agenti: modello unico e puro della chat nativa.
//!
//! Una [`Conversation`] riceve eventi neutri ([`ChatEvent`]) e produce comandi neutri
//! ([`ChatCommand`]). Ogni protocollo (stream-json di Claude Code, ACP, app-server di Codex) è un
//! adattatore di `boundary::system::agent_chat` che traduce da e verso questi tipi: la vista non sa
//! quale agente c'è dietro.
//!
//! Lo stato è tutto e solo la somma degli eventi: anche ciò che fa l'utente (messaggi, coda,
//! risposte) è un evento. Per questo la stessa lista di [`Recorded`], una riga JSON ciascuno, serve
//! a salvare una chat, a riaprirla ([`Conversation::restore`]) e all'agente finto dei test.

pub mod agents;
pub mod commands;
mod conversation;
pub mod delegation;
mod diff;
mod draft;
mod event;
mod history;
mod guard;
pub mod items;
pub mod monk;
pub mod options;
pub mod pasted;
pub mod project_agents;
mod permission;
mod question;
mod queue;
pub mod spritz;
pub mod start;
pub mod task;
mod visible;
pub mod wake;

pub use conversation::{Activity, Conversation, Entry, EntryKind, Outcome, Pending, StepState};
pub use diff::{DiffLine, FileDiff, Hunk, LineKind};
pub use draft::{Draft, Drafts};
pub use event::*;
pub use history::missed;
pub use guard::Guard;
pub use permission::{PermissionKind, PermissionRequest, Rule};
pub use question::{Answer, Answering, Choice, PlanRequest, Question, QuestionRequest};
pub use queue::{Queue, Queued};
pub use visible::visible;
