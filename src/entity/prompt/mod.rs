//! Dominio della finestra del prompt.
//!
//! Qui sta solo la logica pura, indipendente dalla piattaforma: gli allegati (riferimenti e
//! screenshot di una regione dello schermo: ritaglio, miniatura, PNG e riferimento nel «Dopo»).
//! La cattura interattiva e la scrittura su disco stanno in `boundary::platform::capture`.

pub mod attachments;

pub use attachments::{
    Crop, Screenshot, ScreenshotError, capture_path, captures_dir, check_raster, crop, drag_crop,
    encode_png, ensure_can_add, screenshot_reference, screenshot_thumbnail, thumbnail, thumbnail_size,
};
