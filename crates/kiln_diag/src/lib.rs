//! Diagnostics for kiln: ids, warning groups and policy, the `Diag`
//! builder, the thread-safe `DiagEngine`, and clang-compatible text and
//! JSON rendering.
//!
//! See `spec/diag.md` for the normative contract this crate implements.
//!
//! ```ignore
//! let engine = DiagEngine::new(&sm, &opts, TextSink::new(std::io::stderr(), &opts));
//! Diag::new(DiagId::pp_macro_redefined, name)
//!     .arg("FOO")
//!     .note(DiagId::note_previous_definition, prev)
//!     .emit(&engine);
//! if let Some(s) = engine.summary() { eprintln!("{s}"); }
//! ```
#![forbid(unsafe_code)]

mod attribution;
mod clang_groups;
mod columns;
mod diag;
mod engine;
mod groups;
mod ids;
mod inclusions;
mod json;
mod layout;
mod options;
mod physical;
mod policy;
mod pragma;
mod render;
pub mod template;
mod text;
mod unicode_tables;
pub mod verify;

pub use attribution::{
    About, EvalFrames, FrameChain, FrameSpec, InstPhase, InstantiationFrame, NoteKind,
    PrimaryRange, SiteLoc, Spelling, Subject, SubjectRole, SubjectSite, SubjectSpan, TokenSite,
    token_site,
};
pub use columns::escape_diag_text;
pub use diag::{Diag, Diagnostic, FixIt, Label, Level, NoteMsg};
pub use engine::{CaptureMark, DiagEngine, DiagSink, FatalStop, MemorySink, SharedBuffer};
pub use groups::Group;
pub use ids::{DiagClass, DiagId, DiagKind};
pub use inclusions::InclusionEnd;
pub use json::{DiagRecord, JsonSink, RecordLocation, diag_record, diag_records, escape_json};
pub use layout::SCRATCH_BUFFER_NAME;
pub use options::{DEFAULT_TABSTOP, DiagOptions, Format, OptionDiag};
pub use physical::{MacroChain, Physical, PhysicalLoc, physical_loc};
pub use policy::Severity;
pub use pragma::{PragmaSnapshot, pragma_state_digest_at_in};
pub use render::{format_sink, render_diagnostics};
pub use text::{TextSink, text_position};
