//! What a diagnostic is about, as data (`spec/diag.md` §10.6, WP-5447):
//! the written name an error concerns (its subject), the full macro
//! provenance of a token, the instantiation frames an error was emitted
//! under, and the kind of each note. A tooling client joins a record's
//! subject with the written-reference row of the same name by
//! `(file, offset)` (spec/ast.md §18.6) without reading message text.
//!
//! Sema states the subject when it builds a diagnostic
//! ([`crate::Diag::subject`]); the record turns its locations into
//! [`TokenSite`]s ([`crate::diag_record`]). None of it changes what the
//! text or JSON sinks print.

use std::num::NonZeroU32;

use kiln_source::{Loc, SourceManager, Span};

use crate::ids::DiagId;
use crate::physical::{PhysicalLoc, PhysicalParts, physical_parts};

/// Where a token is, by clang's `getFileLoc` (the caret convention, as
/// [`crate::Physical`]): where the argument is written for a
/// macro-argument token, the outermost invocation for any other macro
/// token, the token itself in a file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SiteLoc {
    /// A unique physical position.
    Known(PhysicalLoc),
    /// A compiler-synthesized buffer (`<built-in>`, `<command line>`, a
    /// `<scratch space>` with no physical expansion site).
    Builtin,
    /// No physical location (an invalid location, or a buffer whose text
    /// no longer matches the disk).
    NoLocation,
    /// A pasted token whose expansion ends lie in two files.
    Ambiguous(Vec<PhysicalLoc>),
}

/// Where a token's characters are spelled.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Spelling {
    /// In a source file: for a token written in a file, the token itself
    /// (the same position as [`SiteLoc::Known`]); for a macro-body token,
    /// the bytes of the `#define`; for a macro-argument token, the
    /// argument as written.
    File(PhysicalLoc),
    /// In `<built-in>` or `<command line>` (a predefined or `-D` macro).
    Builtin,
    /// In `<scratch space>`: a token made by `##`, `#` or `_Pragma`.
    Scratch,
    /// Unknown (an invalid location, or a buffer whose text no longer
    /// matches the disk).
    NoLocation,
}

/// The full provenance of one token: its caret position, where it is
/// spelled, and every macro expansion it came through, innermost first.
/// Never cut by `-fmacro-backtrace-limit`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct TokenSite {
    /// The caret position (`getFileLoc`).
    pub loc: SiteLoc,
    /// Where the token's characters are.
    pub spelling: Spelling,
    /// The physical expansion sites, innermost to outermost (outermost
    /// last), as [`crate::MacroChain::expansions`]; empty for a token
    /// written in a file.
    pub expansions: Vec<PhysicalLoc>,
}

impl TokenSite {
    /// A site with no location.
    pub const NONE: TokenSite = TokenSite {
        loc: SiteLoc::NoLocation,
        spelling: Spelling::NoLocation,
        expansions: Vec::new(),
    };

    /// Where the token is spelled, when that is a source file.
    pub fn spelled_at(&self) -> Option<&PhysicalLoc> {
        match &self.spelling {
            Spelling::File(p) => Some(p),
            Spelling::Builtin | Spelling::Scratch | Spelling::NoLocation => None,
        }
    }

    /// Whether the token is spelled in `file` at an offset in `range`
    /// (the bytes of a written name, of a `#define`, ...).
    pub fn spelled_in(&self, file: kiln_source::FileId, range: std::ops::Range<u32>) -> bool {
        self.spelled_at().is_some_and(|p| p.file == file && range.contains(&p.offset))
    }

    /// The outermost expansion site, for a token from a macro.
    pub fn outermost_expansion(&self) -> Option<&PhysicalLoc> {
        self.expansions.last()
    }

    /// Whether the token came from a macro expansion.
    pub fn in_macro(&self) -> bool {
        !self.expansions.is_empty() || !matches!(self.spelling, Spelling::File(_))
    }
}

/// The [`TokenSite`] of `loc` in `sm`.
pub fn token_site(sm: &SourceManager, loc: Loc) -> TokenSite {
    let PhysicalParts { physical, spelling, expansions } = physical_parts(sm, loc);
    let loc = match physical {
        crate::Physical::Known { loc, .. } => SiteLoc::Known(loc),
        crate::Physical::Builtin => SiteLoc::Builtin,
        crate::Physical::NoLocation => SiteLoc::NoLocation,
        crate::Physical::Ambiguous { candidates } => SiteLoc::Ambiguous(candidates),
    };
    TokenSite { loc, spelling, expansions }
}

/// A diagnostic's highlighted primary range: its first label (clang's
/// first streamed `SourceRange`), each end mapped as the caret.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PrimaryRange {
    /// The diagnostic highlights no range.
    None,
    /// `[begin, end)`: `end` is one past the range's last byte.
    Range {
        /// The first byte.
        begin: TokenSite,
        /// One past the last byte.
        end: TokenSite,
    },
}

/// What a written subject is to the error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum SubjectRole {
    /// The name of the function a call names (`f` of `ns::f(x)`), whose
    /// overload resolution failed.
    Callee,
    /// The member name after `.` or `->` of a member call.
    Member,
    /// The operator token of an overloaded operator use (`+`, `[`, `(`,
    /// `->`).
    Operator,
    /// A name whose lookup was ambiguous.
    Name,
    /// The declarator-id of a declaration the error is about (a
    /// redefinition, a kind conflict, an entity used but never defined,
    /// a variable whose constant initialization failed). It joins a
    /// written-reference row only when the table records that name
    /// (a redeclaration); otherwise its `decl` names the declaration.
    Declaration,
    /// A use of the declaration an undefined-but-used error is about
    /// (the first use only).
    Use,
}

/// One written subject of an error.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct SubjectSite {
    /// What the name is to the error.
    pub role: SubjectRole,
    /// The name's first byte: the `lo` of the written-reference row of the
    /// name (spec/ast.md §18.2), mapped as the caret.
    pub begin: TokenSite,
    /// One past the name's last byte (the row's `hi`).
    pub end: TokenSite,
    /// The AST index of the declaration the name denotes or declares,
    /// when the diagnostic's emitter has it (`DeclId::new(index)`; it
    /// identifies a declaration in this parse only).
    pub decl: Option<NonZeroU32>,
}

/// What a record says about the written name its error concerns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Subject {
    /// The diagnostic is of a family that does not record a subject
    /// (spec/diag.md §10.6 lists those that do), or it is a note.
    #[default]
    NotRecorded,
    /// The family records subjects, and this diagnostic concerns no
    /// written name (an implicit conversion, a `static_assert`).
    NoWrittenSubject,
    /// The diagnostic has no location: nothing can be attributed.
    CannotAttribute,
    /// The written names the error is about.
    Sites(Vec<SubjectSite>),
}

/// Whether an instantiation frame was entered while the translation unit
/// was parsed or in the end-of-unit drain of pending instantiations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InstPhase {
    /// During the parse.
    MainParse,
    /// In the end-of-unit drain ([temp.point]/7).
    EndOfUnitDrain,
}

/// One instantiation frame a diagnostic was emitted under.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct InstantiationFrame {
    /// The context note the frame prints (`note_function_template_spec_here`,
    /// `note_template_class_instantiation_here`, ...): the frame's kind.
    pub note: DiagId,
    /// Where the instantiation was required (its point of instantiation):
    /// for a function or class template use, the written name.
    pub poi: TokenSite,
    /// The AST index of the entity instantiated, if any.
    pub entity: Option<NonZeroU32>,
    /// When the frame was entered.
    pub phase: InstPhase,
}

/// Whether [`InstantiationFrame`]s reach the outermost use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FrameChain {
    /// Every frame, out to the outermost one (none when the error is not
    /// in an instantiation).
    #[default]
    Complete,
    /// A drained instantiation whose requesting chain is unknown (queued
    /// by a precompiled header, or recorded without attribution): the
    /// outermost frames are missing.
    Partial,
}

/// The constant evaluator's call frames of a failed evaluation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EvalFrames {
    /// The diagnostic reports no constant evaluation failure.
    #[default]
    NotEvaluation,
    /// The evaluator's "in call to" frames are text notes only, and may
    /// have been cut by `-fconstexpr-backtrace-limit` (`cut`).
    TextOnly {
        /// A "(skipping N calls in backtrace)" note replaced frames.
        cut: bool,
    },
}

/// What a note is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoteKind {
    /// An overload or lookup candidate.
    Candidate,
    /// The previous definition or declaration of a redeclared entity.
    PreviousDefinition,
    /// A use (`used here`).
    UsedHere,
    /// An instantiation context (`in instantiation of ... requested
    /// here`, and the other frame notes).
    RequestedHere,
    /// A constant evaluator call frame (`in call to 'f(1)'`).
    InCallTo,
    /// A macro expansion note (`expanded from macro`, `expanded from
    /// here`, the skipped-expansions note).
    ExpandedFromMacro,
    /// Any other note.
    Other,
}

/// A subject as sema states it: the role, the name's range (kiln
/// locations, as the written-reference row stores it) and the
/// declaration's index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectSpan {
    /// What the name is to the error.
    pub role: SubjectRole,
    /// The name as written.
    pub span: Span,
    /// The declaration's AST index.
    pub decl: Option<NonZeroU32>,
}

/// A subject as sema states it ([`Subject`] in kiln locations).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SubjectSpec {
    #[default]
    NotRecorded,
    /// Stated by the emit site: not recorded there (a constructor failure
    /// of a family that records subjects elsewhere); the family's default
    /// does not apply.
    NotRecordedHere,
    NoWrittenSubject,
    Sites(Vec<SubjectSpan>),
}

/// An instantiation frame as sema states it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSpec {
    /// The frame's context note.
    pub note: DiagId,
    /// Its point of instantiation.
    pub poi: Loc,
    /// The entity's AST index.
    pub entity: Option<NonZeroU32>,
    /// When it was entered.
    pub phase: InstPhase,
}

/// What a [`crate::Diag`] is about (WP-5447): kept off the snapshot (a
/// diagnostic restored from a precompiled header has none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub(crate) subject: SubjectSpec,
    pub(crate) frames: Vec<FrameSpec>,
    pub(crate) chain: FrameChain,
    /// The frames were taken (once, when the diagnostic was first
    /// emitted; a held diagnostic emitted again keeps them).
    pub(crate) frames_set: bool,
    pub(crate) eval: EvalFrames,
    pub(crate) note_kind: Option<NoteKind>,
}

/// The kind of a note of id `id` (`None`: free text) when the emitter
/// did not state one.
pub(crate) fn note_kind_of(id: Option<DiagId>) -> NoteKind {
    let Some(id) = id else { return NoteKind::Other };
    match id {
        DiagId::diag_expanded_from_macro
        | DiagId::diag_expanded_from_here
        | DiagId::diag_backtrace_skipped => NoteKind::ExpandedFromMacro,
        DiagId::note_used_here => NoteKind::UsedHere,
        DiagId::note_previous_definition
        | DiagId::note_previous_declaration
        | DiagId::note_previous_use
        | DiagId::note_using_decl_target
        | DiagId::note_using_decl => NoteKind::PreviousDefinition,
        DiagId::note_ambiguous_candidate => NoteKind::Candidate,
        _ => {
            let name = id.name();
            if name.starts_with("note_ovl_") && name.contains("candidate") {
                NoteKind::Candidate
            } else if is_frame_note(id) {
                NoteKind::RequestedHere
            } else {
                NoteKind::Other
            }
        }
    }
}

/// The context notes of instantiation frames (spec/sema-templates.md
/// §10.1), including the elision note.
fn is_frame_note(id: DiagId) -> bool {
    matches!(
        id,
        DiagId::note_template_class_instantiation_here
            | DiagId::note_template_member_class_here
            | DiagId::note_template_member_function_here
            | DiagId::note_template_exception_spec_here
            | DiagId::note_template_annotation_here
            | DiagId::note_function_template_spec_here
            | DiagId::note_template_static_data_member_def_here
            | DiagId::note_template_type_alias_instantiation_here
            | DiagId::note_template_enum_def_here
            | DiagId::note_template_nsdmi_here
            | DiagId::note_default_arg_instantiation_here
            | DiagId::note_default_function_arg_instantiation_here
            | DiagId::note_template_default_arg_checking
            | DiagId::note_prior_template_arg_substitution
            | DiagId::note_partial_spec_deduct_here
            | DiagId::note_var_template_spec_here
            | DiagId::note_function_template_deduction_instantiation_here
            | DiagId::note_explicit_template_arg_substitution_here
            | DiagId::note_checking_constraints_here
            | DiagId::note_checking_concept_here
            | DiagId::note_constraint_substitution_here
            | DiagId::note_concept_arg_substitution_here
            | DiagId::note_template_requirement_instantiation_here
            | DiagId::note_in_binding_decl_init
            | DiagId::note_building_deduction_guide_here
            | DiagId::note_template_arg_template_params_mismatch
            | DiagId::note_lambda_substitution_here
            | DiagId::note_meta_substitution_here
            | DiagId::note_instantiation_contexts_suppressed
            | DiagId::note_template_recursion_depth
    )
}

/// The record's [`Subject`] for `spec` (`located`: the diagnostic has a
/// location).
pub(crate) fn subject_of(sm: &SourceManager, spec: Option<&SubjectSpec>, located: bool) -> Subject {
    if !located {
        return Subject::CannotAttribute;
    }
    match spec {
        None | Some(SubjectSpec::NotRecorded | SubjectSpec::NotRecordedHere) => {
            Subject::NotRecorded
        }
        Some(SubjectSpec::NoWrittenSubject) => Subject::NoWrittenSubject,
        Some(SubjectSpec::Sites(v)) => Subject::Sites(
            v.iter()
                .map(|s| SubjectSite {
                    role: s.role,
                    begin: token_site(sm, s.span.lo),
                    end: token_site(sm, s.span.hi),
                    decl: s.decl,
                })
                .collect(),
        ),
    }
}

/// The record's frames.
pub(crate) fn frames_of(sm: &SourceManager, frames: &[FrameSpec]) -> Vec<InstantiationFrame> {
    frames
        .iter()
        .map(|f| InstantiationFrame {
            note: f.note,
            poi: token_site(sm, f.poi),
            entity: f.entity,
            phase: f.phase,
        })
        .collect()
}

/// The record's primary range for `span` (`None` when invalid).
pub(crate) fn range_of(sm: &SourceManager, span: Option<Span>) -> PrimaryRange {
    match span {
        Some(s) if s.lo.is_valid() && s.hi.is_valid() => {
            PrimaryRange::Range { begin: token_site(sm, s.lo), end: token_site(sm, s.hi) }
        }
        _ => PrimaryRange::None,
    }
}
