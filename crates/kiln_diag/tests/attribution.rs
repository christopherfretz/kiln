//! What a record is about, at the engine level (`spec/diag.md` §10.6,
//! WP-5447): subjects, frames, note kinds, token sites and the error
//! count, and that none of it changes the rendered output.

mod common;

use common::{json, mac, source, sp, text};
use kiln_diag::{
    Diag, DiagEngine, DiagId, DiagOptions, DiagRecord, FrameChain, FrameSpec, InstPhase, Level,
    MemorySink, NoteKind, PrimaryRange, SCRATCH_BUFFER_NAME, SiteLoc, Spelling, Subject,
    SubjectRole, diag_record, token_site,
};
use kiln_source::{ExpansionKind, SourceManager, Span};

const SRC: &str = "#pragma bogus\nint call = f(1);\nint other;\n";

/// The records of everything `f` emits under `args`.
fn records(
    sm: &SourceManager,
    args: &[&str],
    f: impl FnOnce(&DiagEngine<'_>),
) -> (Vec<DiagRecord>, u32) {
    let opts = DiagOptions::from_args(args);
    let mem = MemorySink::new();
    let e = DiagEngine::new(sm, &opts, mem.clone());
    f(&e);
    let n = e.error_count();
    let recs = mem.take().iter().filter_map(|d| diag_record(sm, &opts, d)).collect();
    (recs, n)
}

#[test]
fn subject_sites_carry_their_token_sites_and_decl() {
    let (sm, f) = source("s.cpp", SRC);
    let (recs, _) = records(&sm, &[], |e| {
        Diag::new(DiagId::sema_ovl_no_viable_function_in_call, sp(&sm, f, 2, 12, 1))
            .arg("f")
            .range(sp(&sm, f, 2, 12, 1))
            .subject(SubjectRole::Callee, sp(&sm, f, 2, 12, 1), Some(7))
            .with_note(
                Diag::new(DiagId::note_ovl_candidate_not_viable, sp(&sm, f, 3, 5, 5)).arg("x"),
            )
            .emit(e);
    });
    let r = &recs[0];
    let Subject::Sites(s) = &r.subject else { panic!("{:?}", r.subject) };
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].role, SubjectRole::Callee);
    assert_eq!(s[0].decl.map(std::num::NonZero::get), Some(7));
    assert_eq!(s[0].begin.spelled_at().unwrap().offset, common::offset(&sm, f, 2, 12));
    assert_eq!(s[0].end.spelled_at().unwrap().offset, common::offset(&sm, f, 2, 13));
    assert!(matches!(r.range, PrimaryRange::Range { .. }));
    // Notes record no subject, and say what they are.
    assert_eq!(r.notes[0].subject, Subject::NotRecorded);
    assert_eq!(r.notes[0].note_kind, Some(NoteKind::Candidate));
    assert_eq!(r.note_kind, None);
}

#[test]
fn not_recorded_no_written_subject_and_cannot_attribute() {
    let (sm, f) = source("s.cpp", SRC);
    let (recs, _) = records(&sm, &[], |e| {
        Diag::new(DiagId::sema_static_assert_failed, sp(&sm, f, 2, 1, 3)).emit(e);
        Diag::new(DiagId::sema_static_assert_failed, sp(&sm, f, 2, 5, 4))
            .no_written_subject()
            .emit(e);
        Diag::new(DiagId::sema_static_assert_failed, Span::INVALID).no_written_subject().emit(e);
    });
    assert_eq!(recs[0].subject, Subject::NotRecorded);
    assert_eq!(recs[1].subject, Subject::NoWrittenSubject);
    assert_eq!(recs[2].subject, Subject::CannotAttribute);
    // A subject once stated stays: `no_written_subject` does not erase
    // sites.
    let (recs, _) = records(&sm, &[], |e| {
        Diag::new(DiagId::sema_redefinition, sp(&sm, f, 3, 5, 5))
            .arg("other")
            .subject(SubjectRole::Declaration, sp(&sm, f, 3, 5, 5), None)
            .no_written_subject()
            .emit(e);
    });
    assert!(matches!(recs[0].subject, Subject::Sites(_)), "{:?}", recs[0].subject);
}

/// An emit site that states its subject is not recorded (a constructor
/// failure under a conversion's id): the record reads `NotRecorded`, the
/// statement counts as stated (so a family's default does not replace
/// it), and a later `no_written_subject` does not override it.
#[test]
fn subject_not_recorded_is_stated() {
    let (sm, f) = source("s.cpp", SRC);
    let d = Diag::new(DiagId::sema_static_assert_failed, sp(&sm, f, 2, 1, 3));
    assert!(!d.subject_stated());
    let d = d.subject_not_recorded();
    assert!(d.subject_stated());
    let (recs, _) = records(&sm, &[], |e| d.no_written_subject().emit(e));
    assert_eq!(recs[0].subject, Subject::NotRecorded);
}

#[test]
fn frames_are_taken_once_and_all_of_them() {
    let (sm, f) = source("s.cpp", SRC);
    let frame = |line| FrameSpec {
        note: DiagId::note_template_class_instantiation_here,
        poi: common::at(&sm, f, line, 1),
        entity: None,
        phase: InstPhase::MainParse,
    };
    let (recs, _) = records(&sm, &[], |e| {
        let mut d = Diag::new(DiagId::sema_redefinition, sp(&sm, f, 3, 5, 5)).arg("other");
        let many: Vec<_> = (0..12).map(|_| frame(2)).collect();
        d.set_frames(many, FrameChain::Partial);
        // A second emission's frames do not replace the first.
        d.set_frames(vec![frame(3)], FrameChain::Complete);
        assert!(d.has_frames());
        d.emit(e);
        Diag::new(DiagId::sema_redefinition, sp(&sm, f, 2, 5, 4)).arg("x").emit(e);
    });
    assert_eq!(recs[0].instantiation.len(), 12);
    assert_eq!(recs[0].instantiation_chain, FrameChain::Partial);
    assert_eq!(recs[0].instantiation[0].phase, InstPhase::MainParse);
    assert!(recs[1].instantiation.is_empty());
    assert_eq!(recs[1].instantiation_chain, FrameChain::Complete);
}

#[test]
fn text_note_kind_and_eval_frames() {
    let (sm, f) = source("s.cpp", SRC);
    let (recs, _) = records(&sm, &[], |e| {
        Diag::new(DiagId::sema_constexpr_var_non_constant, sp(&sm, f, 2, 5, 4))
            .arg("call")
            .note("in call to 'f(1)'", sp(&sm, f, 2, 12, 1))
            .last_note_kind(NoteKind::InCallTo)
            .note("free text", sp(&sm, f, 2, 12, 1))
            .eval_frames(true)
            .emit(e);
    });
    assert_eq!(recs[0].eval_frames, kiln_diag::EvalFrames::TextOnly { cut: true });
    assert_eq!(recs[0].notes[0].note_kind, Some(NoteKind::InCallTo));
    // A text note says nothing by its id.
    assert_eq!(recs[0].notes[1].note_kind, Some(NoteKind::Other));
}

/// `counts_as_error` is the engine's decision: a promoted warning counts,
/// a demoted one does not, and the sum is the engine's count.
#[test]
fn counts_as_error_sums_to_the_engine_count() {
    let (sm, f) = source("s.cpp", SRC);
    for (args, promoted) in [
        (&["-Wunknown-pragmas"][..], false),
        (&["-Wunknown-pragmas", "-Werror"][..], true),
        (&["-Werror=unknown-pragmas"][..], true),
        (&["-Wunknown-pragmas", "-Werror", "-Wno-error=unknown-pragmas"][..], false),
    ] {
        let (recs, n) = records(&sm, args, |e| {
            Diag::new(DiagId::pp_unknown_pragma, sp(&sm, f, 1, 9, 5)).emit(e);
            Diag::new(DiagId::sema_redefinition, sp(&sm, f, 3, 5, 5))
                .arg("other")
                .note(DiagId::note_previous_definition, sp(&sm, f, 2, 5, 4))
                .error_note("an error note", sp(&sm, f, 2, 12, 1))
                .emit(e);
        });
        let pragma = &recs[0];
        assert_eq!(pragma.counts_as_error, promoted, "{args:?}");
        assert_eq!(pragma.level == Level::Error, promoted, "{args:?}");
        let redef = &recs[1];
        assert!(redef.counts_as_error);
        assert!(!redef.notes[0].counts_as_error);
        assert!(redef.notes[1].counts_as_error, "{:?}", redef.notes[1]);
        let sum: u32 = recs
            .iter()
            .map(|r| {
                u32::from(r.counts_as_error)
                    + r.notes.iter().map(|n| u32::from(n.counts_as_error)).sum::<u32>()
            })
            .sum();
        assert_eq!(sum, n, "{args:?}");
    }
}

/// Builtin and scratch spellings are told apart; an ambiguous paste
/// keeps its spelling and chain.
#[test]
fn token_sites_split_builtin_and_scratch() {
    let sm = SourceManager::new();
    let builtin = sm.add_virtual("<built-in>", "#define F 2\n".into()).unwrap();
    let scratch = sm.add_virtual(SCRATCH_BUFFER_NAME, "pasted\n".into()).unwrap();
    let file_a = sm.add_virtual("a.cpp", "int a;\n".into()).unwrap();
    let file_b = sm.add_virtual("b.cpp", "int b;\n".into()).unwrap();

    let exp = sp(&sm, file_a, 1, 5, 1);
    let from_builtin = mac(&sm, sm.loc(builtin, 10), 1, exp, exp);
    let t = token_site(&sm, from_builtin);
    assert_eq!(t.spelling, Spelling::Builtin);
    assert_eq!(t.expansions.len(), 1);
    assert!(matches!(t.loc, SiteLoc::Known(_)));

    let from_scratch = mac(&sm, sm.loc(scratch, 0), 6, exp, exp);
    let t = token_site(&sm, from_scratch);
    assert_eq!(t.spelling, Spelling::Scratch);
    assert_eq!(t.outermost_expansion().unwrap().offset, 4);

    let cross = Span::new(sm.loc(file_a, 4), sm.loc(file_b, 4));
    let cross_paste =
        sm.add_expansion(sm.loc(scratch, 0), 6, cross, ExpansionKind::Macro { name: exp }).unwrap();
    let t = token_site(&sm, cross_paste);
    assert!(matches!(t.loc, SiteLoc::Ambiguous(ref c) if c.len() == 2), "{t:?}");
    assert_eq!(t.spelling, Spelling::Scratch);
    assert!(!t.expansions.is_empty(), "{t:?}");

    let plain = token_site(&sm, sm.loc(file_a, 4));
    assert_eq!(plain.spelled_at().unwrap().offset, 4);
    assert!(!plain.in_macro());
}

/// Subjects, frames and note kinds change no rendered byte.
#[test]
fn attribution_changes_no_output() {
    let (sm, f) = source("s.cpp", SRC);
    let emit = |e: &DiagEngine<'_>, about: bool| {
        let mut d = Diag::new(DiagId::sema_ovl_no_viable_function_in_call, sp(&sm, f, 2, 12, 1))
            .arg("f")
            .note("in call to 'f(1)'", sp(&sm, f, 2, 12, 1));
        if about {
            d = d
                .subject(SubjectRole::Callee, sp(&sm, f, 2, 12, 1), Some(3))
                .last_note_kind(NoteKind::InCallTo)
                .eval_frames(false);
            d.set_frames(Vec::new(), FrameChain::Partial);
        }
        d.emit(e);
    };
    for args in [&["-fno-color-diagnostics"][..], &["-Werror"][..]] {
        assert_eq!(text(&sm, args, |e| emit(e, true)), text(&sm, args, |e| emit(e, false)));
        assert_eq!(json(&sm, args, |e| emit(e, true)), json(&sm, args, |e| emit(e, false)));
    }
}
