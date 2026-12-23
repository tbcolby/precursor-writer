//! Pure logic for the Writer app. Nothing here depends on Xous.
//!
//! * [`buffer`]: text buffer whose cursor never lands inside a UTF-8 sequence.
//! * [`wrap`]: soft wrap into visual rows.
//! * [`markdown`]: line classification and the preview model.
//! * [`library`]: versioned records for documents, journal, settings, draft.
//! * [`dates`]: journal dates.
//! * [`days`]: words written on each day.
//! * [`app`]: the screen state machine driven by F-keys.

pub mod app;
pub mod buffer;
pub mod dates;
pub mod days;
pub mod export;
pub mod library;
pub mod markdown;
pub mod text;
pub mod wrap;

pub use app::{Effect, ScreenId, Writer};
pub use buffer::{Cursor, TextBuffer};

#[cfg(test)]
mod tests;
