//! End-to-end tests for what a diagnostic record says it is about
//! (spec/diag.md §10.6, WP-5447): each family's subject joins, by
//! (spelling file and offset, outermost expansion), the written-reference
//! row of the name it reports; instantiation frames are all there, out to
//! the outermost use; notes say what they are; and `counts_as_error`
//! sums to the engine's error count.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use kiln_diag::{DiagId, Level, token_site};
use kiln_driver::front_end::{
    DiagRecord, EvalFrames, FrameChain, FrontEndOptions, FrontEndReport, InstPhase, NoteKind,
    PrimaryRange, Spelling, Subject, SubjectRole, SubjectSite, TokenSite, run_front_end,
};
use kiln_source::FileId;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln-wp5447-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.0.join(rel);
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The join key of a site: where its token is spelled, and the outermost
/// expansion it came from.
type Key = (Option<(FileId, u32)>, Option<(FileId, u32)>);

fn key(t: &TokenSite) -> Key {
    (
        t.spelled_at().map(|p| (p.file, p.offset)),
        t.outermost_expansion().map(|p| (p.file, p.offset)),
    )
}

/// One written-reference row, as the join sees it.
#[derive(Debug)]
struct Row {
    key: Key,
    spelling: Spelling,
    entity: Option<u32>,
}

/// The unit's main file, its written-reference rows, and its
/// declarations (index and the key of their location).
struct Unit {
    main: FileId,
    rows: Vec<Row>,
    decls: Vec<(u32, Key)>,
}

/// Compiles `main` (with the other `files` beside it) with `args`.
fn compile(
    tag: &str,
    main: &str,
    files: &[(&str, &str)],
    args: &[&str],
    tweak: impl FnOnce(&mut FrontEndOptions),
) -> (FrontEndReport<Unit>, Scratch) {
    let s = Scratch::new(tag);
    for (name, text) in files {
        s.write(name, text);
    }
    let path = s.write("main.cpp", main);
    let mut cl: Vec<String> =
        ["-std=c++20", "-fsyntax-only"].iter().map(|a| (*a).to_owned()).collect();
    cl.extend(args.iter().map(|a| (*a).to_owned()));
    cl.push(path.to_str().unwrap().to_owned());
    let mut o = opts_in(&s.0);
    o.written_refs = true;
    tweak(&mut o);
    let report = run_front_end("kiln++", &cl, o, |unit| {
        let rows = unit
            .ast
            .written_refs
            .iter()
            .map(|(_, r)| {
                let t = token_site(unit.sm, r.range.lo);
                Row {
                    key: key(&t),
                    spelling: t.spelling,
                    entity: r.entity.map(kiln_ast::ids::DeclId::index),
                }
            })
            .collect();
        let decls = unit
            .ast
            .decls
            .ids()
            .map(|d| (d.index(), key(&token_site(unit.sm, unit.ast.decls.get(d).loc()))))
            .collect();
        Unit { main: unit.main_file.unwrap(), rows, decls }
    })
    .unwrap();
    (report, s)
}

fn opts_in(dir: &Path) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.working_directory = Some(dir.to_path_buf());
    o.own_thread = false;
    o
}

fn offset(src: &str, needle: &str) -> u32 {
    u32::try_from(src.find(needle).unwrap_or_else(|| panic!("{needle:?} not in {src}"))).unwrap()
}

/// The one record with diagnostic `id`.
fn record(report: &FrontEndReport<Unit>, id: DiagId) -> &DiagRecord {
    let v: Vec<_> = report.diagnostics.iter().filter(|d| d.id == Some(id)).collect();
    assert_eq!(v.len(), 1, "one {id:?} in {:#?}", report.diagnostics);
    v[0]
}

/// The sites of `rec`'s subject.
fn sites(rec: &DiagRecord) -> &[SubjectSite] {
    match &rec.subject {
        Subject::Sites(v) => v,
        other => panic!("{:?}: no sites but {other:?}", rec.id),
    }
}

/// The row each name site of `rec`'s subject joins, asserting one
/// exists; a declarator-id site joins the declaration instead (its
/// `decl`, else the one declared there): an unqualified declarator-id is
/// no written-reference row (spec/ast.md §18.4).
fn joined<'u>(unit: &'u Unit, rec: &DiagRecord) -> Vec<&'u Row> {
    sites(rec)
        .iter()
        .filter_map(|s| {
            let k = key(&s.begin);
            if s.role == SubjectRole::Declaration {
                let d = unit
                    .decls
                    .iter()
                    .find(|(i, dk)| *dk == k && s.decl.is_none_or(|n| n.get() == *i));
                assert!(d.is_some(), "{:?}: {s:#?} declares nothing", rec.id);
                return None;
            }
            Some(unit.rows.iter().find(|r| r.key == k).unwrap_or_else(|| {
                panic!("{:?}: subject {s:#?} joins no row of {:#?}", rec.id, unit.rows)
            }))
        })
        .collect()
}

/// The one subject site of `rec`, which joins a row, spelled at `at` in
/// the main file, as `role`.
fn one_site_at(
    report: &FrontEndReport<Unit>,
    rec: &DiagRecord,
    role: SubjectRole,
    at: u32,
) -> SubjectSite {
    let unit = report.value.as_ref().unwrap();
    let s = sites(rec);
    assert_eq!(s.len(), 1, "{:?}: {s:#?}", rec.id);
    assert_eq!(s[0].role, role, "{:?}", rec.id);
    let p = s[0].begin.spelled_at().expect("spelled in a file");
    assert_eq!((p.file, p.offset), (unit.main, at), "{:?}: {:#?}", rec.id, s[0]);
    joined(unit, rec);
    s[0].clone()
}

// ---------------------------------------------------------------------------
// Family 1: overload resolution (callee, member, operator).

/// `ns::f(1)`: the subject is `f`, not `ns` (where the caret is), and it
/// joins the row of `f` with the same entity.
#[test]
fn qualified_call_subject_is_the_function_name() {
    let src = "namespace ns { void f(int *); void f(char *); }\nvoid g() { ns::f(1); }\n";
    let (r, _s) = compile("qualified", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    let site = one_site_at(&r, rec, SubjectRole::Callee, offset(src, "f(1)"));
    let unit = r.value.as_ref().unwrap();
    // The caret is on `ns`: a subject read off the caret would not be `f`.
    assert_eq!(rec.caret.spelled_at().unwrap().offset, offset(src, "ns::f(1)"));
    assert_ne!(key(&rec.caret), key(&site.begin));
    assert!(joined(unit, rec)[0].entity.is_none() || site.decl.is_none());
    // The primary range is the callee, `ns::f`.
    match &rec.range {
        PrimaryRange::Range { begin, end } => {
            assert_eq!(begin.spelled_at().unwrap().offset, offset(src, "ns::f(1)"));
            assert_eq!(end.spelled_at().unwrap().offset, offset(src, "(1)"));
        }
        other => panic!("no range: {other:#?}"),
    }
}

/// An ambiguous call and a deleted function: the callee name.
#[test]
fn ambiguous_and_deleted_calls() {
    let src = "void f(int);\nvoid f(long);\nvoid d(int) = delete;\n\
               void g() { f(1.0); d(1); }\n";
    let (r, _s) = compile("ambig", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_ambiguous_call);
    one_site_at(&r, rec, SubjectRole::Callee, offset(src, "f(1.0)"));
    let rec = record(&r, DiagId::sema_call_deleted_function);
    let site = one_site_at(&r, rec, SubjectRole::Callee, offset(src, "d(1)"));
    assert!(site.decl.is_some(), "the deleted function: {site:#?}");
    // The candidate notes say what they are.
    let amb = record(&r, DiagId::sema_ovl_ambiguous_call);
    assert!(amb.notes.iter().any(|n| n.note_kind == Some(NoteKind::Candidate)), "{:#?}", amb.notes);
    assert!(amb.notes.iter().all(|n| n.subject == Subject::NotRecorded));
}

/// `p->m(1)`: the member name.
#[test]
fn member_call_subject_is_the_member_name() {
    let src = "struct S { void m(int *); void m(char *); };\nvoid g(S *p) { p->m(1); }\n";
    let (r, _s) = compile("member", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_member_function_in_call);
    one_site_at(&r, rec, SubjectRole::Member, offset(src, "m(1)"));
}

/// A deleted operator and one with no viable candidate (the built-in
/// fallback's error): the operator token.
#[test]
fn operator_subject_is_the_operator_token() {
    let src = "struct B {};\nvoid operator+(B, B) = delete;\nvoid h(B b) { b + b; }\n";
    let (r, _s) = compile("oper", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_deleted_oper);
    one_site_at(&r, rec, SubjectRole::Operator, offset(src, "+ b;"));

    let src = "struct A {};\nvoid operator+(A, int *);\nvoid h(A a) { a + a; }\n";
    let (r, _s) = compile("oper-nv", src, &[], &[], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.level == Level::Error).expect("an error");
    one_site_at(&r, rec, SubjectRole::Operator, offset(src, "+ a;"));
}

/// The implicit `begin` call of a range-based `for` writes no name: no
/// written subject, though the error is captured and released.
#[test]
fn range_for_implicit_call_has_no_written_subject() {
    let src = "struct R { int *begin(int); int *begin(char *); int *end(); };\nvoid g(R r) { for (int x : r) (void)x; }\n";
    let (r, _s) = compile("rangefor", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_member_function_in_call);
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");
}

/// A range-based `for` in a template: the captured error, released, keeps
/// the frames it was emitted under.
#[test]
fn captured_error_keeps_its_frames() {
    let src = "struct R { int *begin(int); int *begin(char *); int *end(); };\n\
               template <class T> void g(T r) { for (int x : r) (void)x; }\n\
               void h() { g(R{}); }\n";
    let (r, _s) = compile("captured", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_member_function_in_call);
    assert_eq!(rec.instantiation.len(), 1, "{rec:#?}");
    assert_eq!(rec.instantiation_chain, FrameChain::Complete);
    assert_eq!(rec.instantiation[0].poi.spelled_at().unwrap().offset, offset(src, "g(R{})"));
}

// ---------------------------------------------------------------------------
// Families 2-4: ambiguous lookup, redefinition, kind conflict.

#[test]
fn ambiguous_lookup_subject_is_the_name() {
    let src = "namespace A { int x; }\nnamespace B { int x; }\nusing namespace A;\n\
               using namespace B;\nint y = x;\n";
    let (r, _s) = compile("lookup", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ambiguous_reference);
    one_site_at(&r, rec, SubjectRole::Name, offset(src, "x;\n"));
}

#[test]
fn redefinition_and_kind_conflict_are_about_the_declarator() {
    let src = "int v = 1;\nint v = 2;\nint k;\nvoid k();\n";
    let (r, _s) = compile("redef", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_redefinition);
    one_site_at(&r, rec, SubjectRole::Declaration, offset(src, "v = 2"));
    assert_eq!(rec.notes[0].note_kind, Some(NoteKind::PreviousDefinition));
    let rec = record(&r, DiagId::sema_redefinition_different_kind);
    one_site_at(&r, rec, SubjectRole::Declaration, offset(src, "k();"));
}

// ---------------------------------------------------------------------------
// Family 5: undefined but used (the declaration and its first use).

#[test]
fn undefined_used_names_the_declaration_and_first_use() {
    let src = "static void u();\nvoid g() { u(); }\nvoid h() { u(); }\n";
    let (r, _s) = compile("undef", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_undefined_internal);
    let unit = r.value.as_ref().unwrap();
    let s = sites(rec);
    assert_eq!(s.len(), 2, "{s:#?}");
    assert_eq!(s[0].role, SubjectRole::Declaration);
    assert_eq!(s[0].begin.spelled_at().unwrap().offset, offset(src, "u();\nvoid g"));
    assert_eq!(s[1].role, SubjectRole::Use);
    assert_eq!(s[1].begin.spelled_at().unwrap().offset, offset(src, "u(); }\nvoid h"));
    let rows = joined(unit, rec);
    assert_eq!(rows.len(), 1, "the use joins a row");
    assert_eq!(rows[0].entity, s[0].decl.map(std::num::NonZero::get), "{rows:#?}");
    assert_eq!(s[0].decl, s[1].decl);
    assert_eq!(rec.notes[0].note_kind, Some(NoteKind::UsedHere));
}

// ---------------------------------------------------------------------------
// Family 6: constant evaluation.

/// A constexpr variable whose initializer recurses 15 deep: the
/// variable's declarator, and the call frames are text notes, cut.
#[test]
fn constexpr_variable_with_cut_call_frames() {
    let src = "constexpr int bad(int n) { return n ? bad(n - 1) : throw 0; }\n\
               constexpr int cv = bad(15);\n";
    let (r, _s) = compile("constexpr", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_constexpr_var_non_constant);
    one_site_at(&r, rec, SubjectRole::Declaration, offset(src, "cv ="));
    assert_eq!(rec.eval_frames, EvalFrames::TextOnly { cut: true }, "{rec:#?}");
    assert!(rec.notes.iter().any(|n| n.note_kind == Some(NoteKind::InCallTo)), "{rec:#?}");

    let src = "constexpr int bad(int n) { return n ? bad(n - 1) : throw 0; }\n\
               constexpr int cv = bad(2);\n";
    let (r, _s) = compile("constexpr-short", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_constexpr_var_non_constant);
    assert_eq!(rec.eval_frames, EvalFrames::TextOnly { cut: false }, "{rec:#?}");
}

/// A failed `static_assert` and an ambiguous conversion are about no
/// written name, and keep their range.
#[test]
fn static_assert_and_conversion_have_no_written_subject() {
    let src = "static_assert(1 == 2);\n";
    let (r, _s) = compile("sa", src, &[], &[], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.level == Level::Error).expect("an error");
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");
    assert!(matches!(rec.range, PrimaryRange::Range { .. }), "{rec:#?}");
    assert_eq!(rec.eval_frames, EvalFrames::NotEvaluation);

    let src =
        "struct C { operator int(); operator long(); };\nvoid t(C c) { double d = c; (void)d; }\n";
    let (r, _s) = compile("conv", src, &[], &[], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.level == Level::Error).expect("an error");
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");
}

/// A diagnostic of a family that records no subject says so.
#[test]
fn uncovered_family_is_not_recorded() {
    let src = "int z = undeclared_thing;\n";
    let (r, _s) = compile("uncovered", src, &[], &[], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.level == Level::Error).expect("an error");
    assert_eq!(rec.subject, Subject::NotRecorded, "{rec:#?}");
}

// ---------------------------------------------------------------------------
// Macros.

const NS_F: &str =
    "namespace ns { void f(int *); void f(char *); void fn(int *); void fn(char *); }\n";

/// A callee written in a macro body: the subject is spelled in the
/// `#define` and expanded at the invocation, and joins its row.
#[test]
fn subject_in_macro_body() {
    let src = format!("{NS_F}#define CALL(x) ns::f(x)\nvoid g() {{ CALL(1); }}\n");
    let (r, _s) = compile("macro-body", &src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    let s = one_site_at(&r, rec, SubjectRole::Callee, offset(&src, "f(x)"));
    let exp = s.begin.outermost_expansion().expect("expanded");
    assert_eq!(exp.offset, offset(&src, "CALL(1)"));
}

/// A callee written as a macro argument: spelled where the argument is.
#[test]
fn subject_in_macro_argument() {
    let src = format!("{NS_F}#define ID(x) x\nvoid g() {{ ID(ns::f)(1); }}\n");
    let (r, _s) = compile("macro-arg", &src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    let s = one_site_at(&r, rec, SubjectRole::Callee, offset(&src, "f)(1)"));
    assert!(s.begin.in_macro());
}

/// A callee pasted with `##`: spelled in scratch space, and still joins.
#[test]
fn subject_pasted_in_scratch_space() {
    let src = format!("{NS_F}#define CAT(a, b) a##b\nvoid g() {{ ns::CAT(f, n)(1); }}\n");
    let (r, _s) = compile("paste", &src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    let s = sites(rec);
    assert_eq!(s.len(), 1, "{s:#?}");
    assert_eq!(s[0].begin.spelling, Spelling::Scratch, "{s:#?}");
    let rows = joined(r.value.as_ref().unwrap(), rec);
    assert_eq!(rows[0].spelling, Spelling::Scratch);
}

/// A macro chain twelve deep: the caret's chain is all there, though the
/// rendered expansion notes are cut by `-fmacro-backtrace-limit`.
#[test]
fn macro_chain_beyond_the_limit_is_uncut() {
    let mut src = format!("{NS_F}#define M0(x) ns::f(x)\n");
    for i in 1..12 {
        writeln!(src, "#define M{i}(x) M{}(x)", i - 1).unwrap();
    }
    src.push_str("void g() { M11(1); }\n");
    let (r, _s) = compile("nested", &src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    assert_eq!(rec.caret.expansions.len(), 12, "{:#?}", rec.caret);
    let s = one_site_at(&r, rec, SubjectRole::Callee, offset(&src, "f(x)"));
    assert_eq!(s.begin.expansions.len(), 12);
    let shown = rec.notes.iter().filter(|n| n.note_kind == Some(NoteKind::ExpandedFromMacro));
    assert!(shown.count() < 12, "the rendered notes are cut: {:#?}", rec.notes);
}

// ---------------------------------------------------------------------------
// Instantiation frames.

/// A class-template chain twelve deep in the parse: every frame, though
/// the rendered notes stop at `-ftemplate-backtrace-limit`.
#[test]
fn instantiation_chain_beyond_the_limit() {
    let src = "template <int N> struct R { using T = typename R<N - 1>::T; };\n\
               template <> struct R<0> {};\nR<12>::T x;\n";
    let (r, _s) = compile("chain", src, &[], &[], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.level == Level::Error).expect("an error");
    assert_eq!(rec.instantiation.len(), 12, "{:#?}", rec.instantiation);
    assert_eq!(rec.instantiation_chain, FrameChain::Complete);
    assert!(rec.instantiation.iter().all(|f| f.phase == InstPhase::MainParse));
    let outer = rec.instantiation.last().unwrap();
    assert_eq!(outer.poi.spelled_at().unwrap().offset, offset(src, "R<12>"));
    let shown = rec.notes.iter().filter(|n| n.note_kind == Some(NoteKind::RequestedHere)).count();
    assert!(shown < 12, "rendered frames are cut: {shown}");
}

/// `h<int>` is queued while `a<int>` (deduced return type, so
/// instantiated at once in the parse) is on the stack, and instantiated
/// in the end-of-unit drain, where that stack is gone.
const DRAIN: &str = "void take(int *);\nvoid take(char *);\n\
    template <class T> void h(T t) { take(t); }\n\
    template <class T> auto a(T t) { h(t); return 0; }\n\
    int z = a(1);\n";

/// With `drain_inst_chains`, the drained frames continue through the
/// frames that queued them, out to the use in the parse.
#[test]
fn drained_chain_with_the_switch_is_complete() {
    let (r, _s) = compile("drain-on", DRAIN, &[], &[], |o| o.drain_inst_chains = true);
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    one_site_at(&r, rec, SubjectRole::Callee, offset(DRAIN, "take(t); }"));
    assert_eq!(rec.instantiation_chain, FrameChain::Complete, "{:#?}", rec.instantiation);
    let phases: Vec<_> = rec.instantiation.iter().map(|f| f.phase).collect();
    assert_eq!(phases, [InstPhase::EndOfUnitDrain, InstPhase::MainParse], "{rec:#?}");
    let poi = |i: usize| rec.instantiation[i].poi.spelled_at().unwrap().offset;
    assert_eq!(poi(0), offset(DRAIN, "h(t); return"));
    assert_eq!(poi(1), offset(DRAIN, "a(1)"));
}

/// Without the switch, a drained chain says it is partial: never
/// complete with a short list.
#[test]
fn drained_chain_without_the_switch_is_partial() {
    let (r, _s) = compile("drain-off", DRAIN, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    assert_eq!(rec.instantiation_chain, FrameChain::Partial, "{:#?}", rec.instantiation);
    assert_eq!(rec.instantiation.len(), 1, "{:#?}", rec.instantiation);
}

/// A recursion instantiated eagerly inside the drain keeps every frame
/// on the stack: thirteen of them, complete without the switch.
#[test]
fn deep_drained_recursion_is_complete() {
    let src = "void take(int *);\nvoid take(char *);\n\
        template <class T, int N> void f(T t) { if constexpr (N == 0) take(t); else f<T, N - 1>(t); }\n\
        void g() { f<int, 12>(1); }\n";
    let (r, _s) = compile("drain-deep", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    assert_eq!(rec.instantiation.len(), 13, "{:#?}", rec.instantiation);
    assert_eq!(rec.instantiation_chain, FrameChain::Complete);
    assert!(rec.instantiation.iter().all(|f| f.phase == InstPhase::EndOfUnitDrain));
    let outer = rec.instantiation.last().unwrap();
    assert_eq!(outer.poi.spelled_at().unwrap().offset, offset(src, "f<int, 12>(1)"));
}

/// The rendered output is the same with and without the switch.
#[test]
fn drain_switch_does_not_change_the_output() {
    let (a, _s) = compile("drain-text-on", DRAIN, &[], &[], |o| o.drain_inst_chains = true);
    let (b, _t) = compile("drain-text-off", DRAIN, &[], &[], |_| {});
    let text = |r: &FrontEndReport<Unit>| {
        r.diagnostics
            .iter()
            .map(|d| (d.message.clone(), d.notes.iter().map(|n| n.message.clone()).collect()))
            .collect::<Vec<(String, Vec<String>)>>()
    };
    assert_eq!(text(&a), text(&b));
}

/// An error in a header template instantiated from the main file: the
/// subject is in the header, the frame's point of instantiation in main.
#[test]
fn error_in_header_instantiated_from_main() {
    let header =
        "void take(int *);\nvoid take(char *);\ntemplate <class T> void h(T t) { take(t); }\n";
    let src = "#include \"h.h\"\nvoid g() { h(1); }\n";
    let (r, _s) = compile("header", src, &[("h.h", header)], &[], |_| {});
    let unit = r.value.as_ref().unwrap();
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    let s = sites(rec);
    let p = s[0].begin.spelled_at().unwrap();
    assert_ne!(p.file, unit.main);
    assert_eq!(p.offset, offset(header, "take(t)"));
    joined(unit, rec);
    assert_eq!(rec.instantiation.len(), 1);
    assert_eq!(rec.instantiation_chain, FrameChain::Complete);
    let poi = rec.instantiation[0].poi.spelled_at().unwrap();
    assert_eq!((poi.file, poi.offset), (unit.main, offset(src, "h(1)")));
}

// ---------------------------------------------------------------------------
// Locationless records and the error count.

#[test]
fn locationless_record_cannot_attribute() {
    let src = "int a = x1;\nint b = x2;\nint c = x3;\n";
    let (r, _s) = compile("errlimit", src, &[], &["-ferror-limit=1"], |_| {});
    let rec = r.diagnostics.iter().find(|d| d.location.is_none()).expect("locationless");
    assert_eq!(rec.subject, Subject::CannotAttribute, "{rec:#?}");
}

/// Records and notes marked `counts_as_error` sum to the engine's count.
fn assert_error_sum(r: &FrontEndReport<Unit>) {
    let sum: u32 = r
        .diagnostics
        .iter()
        .map(|d| {
            u32::from(d.counts_as_error)
                + d.notes.iter().map(|n| u32::from(n.counts_as_error)).sum::<u32>()
        })
        .sum();
    assert_eq!(sum, r.errors, "{:#?}", r.diagnostics);
}

#[test]
fn counts_as_error_is_the_engine_count() {
    let src = "int f() { int unused_var; return 0; }\nint v = 1;\nint v = 2;\n";
    let warn = ["-Wunused-variable"];
    for (args, promoted) in [
        (&[][..], false),
        (&["-Werror"][..], true),
        (&["-Werror=unused-variable"][..], true),
        (&["-Werror", "-Wno-error=unused-variable"][..], false),
    ] {
        let all: Vec<&str> = warn.iter().chain(args).copied().collect();
        let (r, _s) = compile("count", src, &[], &all, |_| {});
        let unused = r
            .diagnostics
            .iter()
            .find(|d| d.message.contains("unused_var"))
            .unwrap_or_else(|| panic!("{args:?}: {:#?}", r.diagnostics));
        assert_eq!(unused.counts_as_error, promoted, "{args:?}: {unused:#?}");
        let redef = record(&r, DiagId::sema_redefinition);
        assert!(redef.counts_as_error);
        assert!(!redef.notes.is_empty() && redef.notes.iter().all(|n| !n.counts_as_error));
        assert_error_sum(&r);
    }
}

/// An evaluation note printed at error severity counts, and is marked so;
/// the sum still matches.
#[test]
fn error_note_counts_as_error() {
    let src = "typedef int v4 __attribute__((vector_size(16)));\n\
               constexpr v4 cx = {1, 2, 3, 4};\n\
               constexpr v4 c2 = __builtin_shufflevector(cx, cx, -1, 2, 1, 0);\n";
    let (r, _s) = compile("errnote", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_constexpr_var_non_constant);
    assert!(rec.counts_as_error);
    let n = rec.notes.iter().find(|n| n.level == Level::Error).expect("an error note");
    assert!(n.counts_as_error, "{n:#?}");
    assert!(rec.notes.iter().filter(|n| n.level == Level::Note).all(|n| !n.counts_as_error));
    assert_error_sum(&r);
}

/// An error emitted while the engine holds a typo speculation
/// (`fum<int>`, settled after the full expression) is released after the
/// speculation's own error, and keeps its subject.
#[test]
fn error_held_by_typo_speculation_keeps_its_subject() {
    let src = "template <class T> int fun(T);\nvoid f(int *);\nvoid f(char *);\n\
               int g() { return fum<int>(1) + (f(1), 0); }\n";
    let (r, _s) = compile("typo", src, &[], &[], |_| {});
    let ids: Vec<_> = r.diagnostics.iter().map(|d| d.id).collect();
    assert_eq!(
        ids,
        [Some(DiagId::sema_undeclared_var_use), Some(DiagId::sema_ovl_no_viable_function_in_call)],
        "held, then released after the speculation's error"
    );
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    one_site_at(&r, rec, SubjectRole::Callee, offset(src, "f(1), 0"));
}

// ---------------------------------------------------------------------------
// Round 2: deleted functions, constructors in casts, constinit and
// immediate invocations, vtables in the drain, names spelled with a UCN
// or a line splice.

/// The record with diagnostic `id` whose caret is spelled at `at` in the
/// main file.
fn record_at(report: &FrontEndReport<Unit>, id: DiagId, at: u32) -> &DiagRecord {
    let v: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.id == Some(id) && d.caret.spelled_at().is_some_and(|p| p.offset == at))
        .collect();
    assert_eq!(v.len(), 1, "one {id:?} at {at} in {:#?}", report.diagnostics);
    v[0]
}

/// `rec`'s one subject site: spelled at `at` in the main file, as `role`,
/// naming a declaration, and joining the written-reference row at its
/// position whose entity is that declaration.
fn joins_entity_at(report: &FrontEndReport<Unit>, rec: &DiagRecord, role: SubjectRole, at: u32) {
    let unit = report.value.as_ref().unwrap();
    let s = sites(rec);
    assert_eq!(s.len(), 1, "{:?}: {s:#?}", rec.id);
    assert_eq!(s[0].role, role, "{:?}: {s:#?}", rec.id);
    let p = s[0].begin.spelled_at().expect("spelled in a file");
    assert_eq!((p.file, p.offset), (unit.main, at), "{:?}: {:#?}", rec.id, s[0]);
    let decl = s[0].decl.expect("the deleted function").get();
    let k = key(&s[0].begin);
    assert!(
        unit.rows.iter().any(|r| r.key == k && r.entity == Some(decl)),
        "{:?}: {:#?} joins no row naming {decl}: {:#?}",
        rec.id,
        s[0],
        unit.rows.iter().filter(|r| r.key == k).collect::<Vec<_>>()
    );
}

const DELETED: &str = "namespace ns { void d(int) = delete; }\n\
    struct S {\n  void dm() = delete;\n  int operator+(int) = delete;\n\
    \x20 operator int() = delete;\n  ~S() = delete;\n  void operator()(int) = delete;\n};\n\
    struct T { void operator delete(void *) = delete; };\n\
    struct U { void *operator new(decltype(sizeof 0)) = delete; };\n\
    void g(S s, S *p, T *t) {\n  ns::d(1);\n  s.dm();\n  p->dm();\n  s.operator+(1);\n\
    \x20 s.operator int();\n  p->~S();\n  delete p;\n  delete t;\n  s(1);\n  new U;\n}\n";

/// Every use of a deleted function names what is written at the use, and
/// joins the row whose entity is the deleted function; a use that writes
/// no name (a delete-expression, a new-expression) has no written subject.
#[test]
fn deleted_function_uses_name_the_written_name() {
    let src = DELETED;
    let (r, _s) = compile("deleted-uses", src, &[], &[], |_| {});
    let id = DiagId::sema_use_deleted_function;
    let at = |n: &str| offset(src, n);
    for (caret, role, name) in [
        ("d(1)", SubjectRole::Callee, "d(1)"),
        ("dm();\n  p", SubjectRole::Member, "dm();\n  p"),
        ("dm();\n  s.operator+", SubjectRole::Member, "dm();\n  s.operator+"),
        ("operator+(1)", SubjectRole::Member, "operator+(1)"),
        ("operator int();\n  p", SubjectRole::Member, "operator int();\n  p"),
        // The caret is on `~`; the row of a destructor name is `S`'s.
        ("~S();\n  delete", SubjectRole::Member, "S();\n  delete"),
    ] {
        let rec = record_at(&r, id, at(caret));
        joins_entity_at(&r, rec, role, at(name));
    }
    // The deleted `operator()` named again at the `(`: the operator
    // token's row (which records no entity for a call that failed).
    let rec = record_at(&r, id, at("(1);\n  new"));
    let site = one_site_at(&r, rec, SubjectRole::Operator, at("(1);\n  new"));
    assert!(site.decl.is_some(), "{site:#?}");
    // The delete-expressions: the destructor and the deallocation
    // function are implicit.
    for caret in ["delete p", "delete t"] {
        let rec = record_at(&r, id, at(caret));
        assert_eq!(rec.subject, Subject::NoWrittenSubject, "{caret}: {rec:#?}");
    }
    // The new-expression's allocation function.
    let rec = record(&r, DiagId::sema_call_deleted_function);
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");
    // The object call's own error is about the `(` too... its caret is on
    // `s`, its subject the call's operator token.
    let rec = record(&r, DiagId::sema_ovl_deleted_object_call);
    assert!(matches!(rec.subject, Subject::Sites(_)), "{rec:#?}");
}

/// A cast to a class whose constructors fail is a constructor failure:
/// not recorded (constructors are not in this package), never "no
/// written subject"; a cast whose conversion functions fail has none.
#[test]
fn constructor_cast_is_not_recorded_but_conversion_function_cast_has_no_subject() {
    let src = "struct S { S(int *); S(char *); };\n\
               void f() { S(3); static_cast<S>(3); (S)4; }\n";
    let (r, _s) = compile("ctor-cast", src, &[], &[], |_| {});
    let recs: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.id == Some(DiagId::sema_ovl_no_conversion_in_cast))
        .collect();
    assert_eq!(recs.len(), 3, "{:#?}", r.diagnostics);
    for rec in recs {
        assert_eq!(rec.subject, Subject::NotRecorded, "{rec:#?}");
    }
    let src = "struct E { E(long); E(short); };\nvoid f() { E e = 1; (void)e; }\n";
    let (r, _s) = compile("ctor-conv", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_ambiguous_conversion);
    assert_eq!(rec.subject, Subject::NotRecorded, "{rec:#?}");

    // A deleted constructor chosen for the cast (both the class-source
    // path and the constructor path): not recorded either.
    let src = "struct D { D(int) = delete; };\n\
               void f() { (void)static_cast<D>(1); (void)D(2); }\n\
               struct B {}; struct C { C(const B &) = delete; };\n\
               void g(B b) { (void)static_cast<C>(b); }\n";
    let (r, _s) = compile("deleted-ctor-cast", src, &[], &[], |_| {});
    let recs: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.id == Some(DiagId::sema_ovl_deleted_conversion_in_cast))
        .collect();
    assert_eq!(recs.len(), 3, "{:#?}", r.diagnostics);
    for rec in recs {
        assert_eq!(rec.subject, Subject::NotRecorded, "{rec:#?}");
    }
    // A deleted conversion function under the same id: none written.
    let src = "struct E { operator int() = delete; };\n\
               void h(E e) { (void)static_cast<int>(e); }\n";
    let (r, _s) = compile("deleted-conv-cast", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_deleted_conversion_in_cast);
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");

    let src = "struct C { operator int(); operator long(); };\n\
               void f(C c) { static_cast<double>(c); }\n";
    let (r, _s) = compile("conv-cast", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_ambiguous_conversion_in_cast);
    assert_eq!(rec.subject, Subject::NoWrittenSubject, "{rec:#?}");
}

/// A `constinit` variable (and one with `require_constant_initialization`)
/// whose initializer is not constant: the variable's declarator.
#[test]
fn constinit_failure_is_about_the_variable() {
    let src = "int nc();\nconstinit int ci = nc();\n\
               [[clang::require_constant_initialization]] int rc = nc();\n";
    let (r, _s) = compile("constinit", src, &[], &[], |_| {});
    let recs: Vec<_> = r
        .diagnostics
        .iter()
        .filter(|d| d.id == Some(DiagId::sema_constinit_non_constant))
        .collect();
    assert_eq!(recs.len(), 2, "{:#?}", r.diagnostics);
    one_site_at(&r, recs[0], SubjectRole::Declaration, offset(src, "ci ="));
    assert!(matches!(recs[0].eval_frames, EvalFrames::TextOnly { .. }), "{:#?}", recs[0]);
    one_site_at(&r, recs[1], SubjectRole::Declaration, offset(src, "rc ="));
}

/// A failed immediate invocation: the callee as written, joined with the
/// row of `ce` (and of the member `mce`).
#[test]
fn immediate_invocation_is_about_the_callee() {
    let src = "consteval int ce(int n) { if (n) throw 0; return 0; }\n\
               struct M { consteval int mce(int n) const { if (n) throw 0; return 0; } };\n\
               int y = ce(1);\nconstexpr M m{};\nint w = m.mce(1);\n";
    let (r, _s) = compile("consteval", src, &[], &[], |_| {});
    let id = DiagId::sema_immediate_call_non_constant;
    let rec = r
        .diagnostics
        .iter()
        .find(|d| d.id == Some(id) && d.message.contains("'ce'"))
        .unwrap_or_else(|| panic!("{:#?}", r.diagnostics));
    joins_entity_at(&r, rec, SubjectRole::Callee, offset(src, "ce(1)"));
    let rec = r
        .diagnostics
        .iter()
        .find(|d| d.id == Some(id) && d.message.contains("mce"))
        .unwrap_or_else(|| panic!("{:#?}", r.diagnostics));
    joins_entity_at(&r, rec, SubjectRole::Member, offset(src, "mce(1)"));
}

const VTABLE: &str = "void take(int *);\nvoid take(char *);\n\
    template <class T> struct V { virtual void f(T t) { take(t); } };\n";

/// A virtual member instantiated in the drain because the vtable was
/// used in the parse: the chain is complete, with its one frame.
#[test]
fn vtable_use_in_the_parse_drains_complete() {
    let src = format!("{VTABLE}V<int> v;\n");
    for on in [true, false] {
        let (r, _s) = compile("vtable", &src, &[], &[], |o| o.drain_inst_chains = on);
        let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
        assert_eq!(rec.instantiation_chain, FrameChain::Complete, "{on}: {rec:#?}");
        assert_eq!(rec.instantiation.len(), 1, "{on}: {:#?}", rec.instantiation);
        assert_eq!(rec.instantiation[0].phase, InstPhase::EndOfUnitDrain);
    }
}

/// The vtable is used inside `mk<int>`, instantiated in the parse: with
/// the switch the chain goes on through `mk<int>` to `mk(1)`, complete;
/// without it, it says it is partial.
#[test]
fn vtable_use_inside_an_instantiation_carries_its_chain() {
    let src =
        format!("{VTABLE}template <class T> auto mk(T) {{ V<T> v; return 0; }}\nint z = mk(1);\n");
    let (r, _s) = compile("vtable-mk", &src, &[], &[], |o| o.drain_inst_chains = true);
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    assert_eq!(rec.instantiation_chain, FrameChain::Complete, "{:#?}", rec.instantiation);
    let phases: Vec<_> = rec.instantiation.iter().map(|f| f.phase).collect();
    assert_eq!(phases, [InstPhase::EndOfUnitDrain, InstPhase::MainParse], "{rec:#?}");
    let outer = rec.instantiation.last().unwrap();
    assert_eq!(outer.poi.spelled_at().unwrap().offset, offset(&src, "mk(1)"));

    let (r, _s) = compile("vtable-mk-off", &src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    assert_eq!(rec.instantiation_chain, FrameChain::Partial, "{:#?}", rec.instantiation);
}

/// A callee whose name is spelled with a universal-character-name, or
/// split by a line splice, is still the written name: the guard compares
/// the token as lexed, not its raw bytes.
#[test]
fn name_spelled_with_ucn_or_line_splice_is_written() {
    let src = "void caf\\u00e9(int *);\nvoid caf\\u00e9(char *);\n\
               void g() { caf\\u00e9(1); }\n";
    let (r, _s) = compile("ucn", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    one_site_at(&r, rec, SubjectRole::Callee, offset(src, "caf\\u00e9(1)"));

    let src = "void foo(int *);\nvoid foo(char *);\nvoid g() { fo\\\no(1); }\n";
    let (r, _s) = compile("splice", src, &[], &[], |_| {});
    let rec = record(&r, DiagId::sema_ovl_no_viable_function_in_call);
    one_site_at(&r, rec, SubjectRole::Callee, offset(src, "fo\\\no(1)"));
}
