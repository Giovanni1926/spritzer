//! **Control**: i casi d'uso di spritzer, cioè l'orchestrazione fra entity e boundary.
//!
//! `App` riceve gli eventi dell'utente e dei processi, decide cosa fare usando le entity e
//! chiede ai boundary di mostrarlo (disegno, finestra, PTY, browser, sistema).
//!
//! Regola: il controllo dipende da `entity` e dalle porte neutre di `boundary`; i dettagli
//! della piattaforma restano in `boundary::platform`.

pub mod app;
pub mod input;
pub mod pty;
pub mod workspace;
