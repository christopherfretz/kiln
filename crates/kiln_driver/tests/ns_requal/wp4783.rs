//! WP-4783: Valid function-template redeclaration reorders must certify (both
//! placed and unplaced) instead of over-refusing with `NoEvidence`, while
//! keeping default-argument, reachability, constraint, and signature-rebind
//! hazards strictly refused.

use std::fmt::Write as _;
use std::ops::Range;
use std::process::Command;
use std::time::Instant;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef, view_steps};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Span;

use super::{Scratch, ns, parse_at_compat, row, spell};

const FORMS: [MemberDeclaratorForm; 3] = [
    MemberDeclaratorForm::Unrooted,
    MemberDeclaratorForm::ParenthesizedRooted,
    MemberDeclaratorForm::TrailingReturn,
];

fn offsets(fe: &FrontEnd<'_, '_>, span: Span) -> Range<usize> {
    let off = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    off(span.lo)..off(span.hi)
}

fn apply_edits(source: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    let mut out = source.to_owned();
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

fn apply_declarator_form(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    edit: &kiln_driver::MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    written_id: &str,
    skip: usize,
) -> Vec<(Range<usize>, String)> {
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&source[id.clone()], written_id);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != MemberDeclaratorForm::Unrooted);
    let mut qualified = format!("{prefix}{}", &written_id[skip..]);
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id, qualified)];
    if let Some((return_type, insert)) = edit.trailing_return {
        assert_eq!(form, MemberDeclaratorForm::TrailingReturn);
        let returning = offsets(fe, return_type);
        let insert_off = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        edits.push((insert_off..insert_off, format!(" -> {}", &source[returning.clone()])));
        edits.push((returning, "auto".to_owned()));
    } else {
        assert_ne!(form, MemberDeclaratorForm::TrailingReturn);
    }
    edits
}

fn nth_member(
    ast: &kiln_ast::Ast,
    scope: kiln_ast::DeclId,
    name: &str,
    nth: usize,
) -> kiln_ast::DeclId {
    let mut openings: Vec<kiln_ast::DeclId> = ast.redecls_of(scope).collect();
    openings.reverse();
    openings
        .into_iter()
        .flat_map(|op| ast.members(op))
        .filter(|&d| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name}[{nth}]"))
}

fn clang_compile_and_run(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("wp4783-ok-{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {compiler} check for {label}: {e}");
            return;
        }
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} {label} returned {status}:\n{source}");
}

fn clang_must_reject(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("wp4783-reject-{label}-{compat}.cpp"), source);
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).args(["-std=c++20", "-fsyntax-only"]).arg(&path).output() {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping {compiler} reject check for {label}: {e}");
                return;
            }
            Err(e) => panic!("{compiler} {label}: {e}"),
        };
    assert!(
        !output.status.success(),
        "{compiler} {label} unexpectedly accepted ill-formed edit:\n{source}"
    );
}

fn assert_all_forms_refuse(
    session: &RequalSession<'_, '_>,
    def_id: kiln_ast::written_refs::WrittenRefId,
    n_ns: NsRef,
    ctx: &str,
) {
    assert!(
        respell_admissible(session, def_id, 1, n_ns, false).is_err(),
        "{ctx}: plain must refuse"
    );
    for form in FORMS {
        assert!(
            respell_namespace_declarator_admissible(session, def_id, 1, n_ns, form).is_err(),
            "{ctx}: {form:?} must refuse"
        );
    }
}

struct ValidFnTemplateCase {
    label: &'static str,
    target_nth: usize,
    moved_text: &'static str,
    moved_occ: usize,
    also_unplaced: bool,
    source: &'static str,
}

const VALID_FN_TEMPLATE_CASES: &[ValidFnTemplateCase] = &[
    ValidFnTemplateCase {
        label: "repro-no-defaults",
        target_nth: 1,
        moved_text: "template<class T> void h(T);",
        moved_occ: 1,
        also_unplaced: true,
        source: "\
namespace N {
  /*P*/
  template<class T> void h(T);
  template<class T> void h(T);
  template<class T> void h(T) {}
  void g();
}
void N::g() {}
int main() { N::h(42); N::g(); return 0; }
",
    },
    ValidFnTemplateCase {
        label: "placed-earliest-non-defining-moved-earlier",
        target_nth: 0,
        moved_text: "template<class T> int h(T);",
        moved_occ: 0,
        // Unplaced move of the earliest declaration could land past a use
        // between `h[0]` and `h[1]`, so only the placed earlier move certifies.
        also_unplaced: false,
        source: "\
namespace N {
  /*P*/
  int unrelated();
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T x) { return int(x); }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(42) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "multi-param-nttp-and-auto",
        target_nth: 1,
        moved_text: "template<class T, int K, auto V, T U> int h(T, int);",
        moved_occ: 1,
        also_unplaced: true,
        source: "\
namespace N {
  /*P*/
  template<class T, int K, auto V, T U> int h(T, int);
  template<class T, int K, auto V, T U> int h(T, int);
  template<class T, int K, auto V, T U> int h(T x, int y) { return int(x) + K + int(V) + int(U) + y; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h<int, 10, 20, 5>(3, 4) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "pack-ttp-and-trailing-return",
        target_nth: 1,
        moved_text: "template<template<class> class TT, class T, class... Ts> auto h(TT<T>, Ts...) -> T;",
        moved_occ: 1,
        also_unplaced: true,
        source: "\
template<class X> struct Box { X v; };
namespace N {
  /*P*/
  template<template<class> class TT, class T, class... Ts> auto h(TT<T>, Ts...) -> T;
  template<template<class> class TT, class T, class... Ts> auto h(TT<T>, Ts...) -> T;
  template<template<class> class TT, class T, class... Ts> auto h(TT<T> b, Ts...) -> T { return b.v; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(Box<int>{42}, 1, 2) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "valid-template-defaults-unordered",
        target_nth: 1,
        moved_text: "template<class T = char, class U> int h(T, U);",
        moved_occ: 0,
        also_unplaced: true,
        source: "\
namespace N {
  /*P*/
  template<class T, class U = int> int h(T, U);
  template<class T = char, class U> int h(T, U);
  template<class T, class U> int h(T a, U b) { return int(a) + int(b); }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(char(2), 40) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "placed-defaultless-stays-after-fn-default",
        target_nth: 2,
        moved_text: "template<class T> int h(T, int);",
        moved_occ: 1,
        also_unplaced: false,
        source: "\
namespace N {
  template<class T> int h(T, int = 40);
  /*P*/
  template<class T> int h(T, int);
  template<class T> int h(T, int);
  template<class T> int h(T a, int b) { return int(a) + b; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(2) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "frozen-class-template-in-param-placed",
        target_nth: 1,
        moved_text: "template<class T> int h(Box<T>);",
        moved_occ: 1,
        // `Box` is inside `N`, so unplaced paste could land before `Box`;
        // placed paste at `/*P*/` is after `Box` (before `exact_edit_front`).
        also_unplaced: false,
        source: "\
namespace N {
  template<class T> struct Box { T v; };
  /*P*/
  template<class T> int h(Box<T>);
  template<class T> int h(Box<T>);
  template<class T> int h(Box<T> b) { return int(b.v); }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(N::Box<int>{42}) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "frozen-global-class-template-in-param",
        target_nth: 1,
        moved_text: "template<class T> int h(Box<T>);",
        moved_occ: 1,
        also_unplaced: true,
        source: "\
template<class T> struct Box { T v; };
namespace N {
  /*P*/
  template<class T> int h(Box<T>);
  template<class T> int h(Box<T>);
  template<class T> int h(Box<T> b) { return int(b.v); }
  void g();
}
void N::g() {}
int main() { N::g(); return N::h(Box<int>{42}) != 42; }
",
    },
    ValidFnTemplateCase {
        label: "placed-after-earliest-with-prior-caller",
        target_nth: 2,
        moved_text: "template<class T> int h(T);",
        moved_occ: 1,
        // `caller()` calls `h(0)` before the 1st template `h`, so unplaced
        // paste could capture `caller()`, whereas placing at `/*P*/` (after
        // the 1st template `h`) does not grow the reachable region.
        also_unplaced: false,
        source: "\
namespace N {
  int h(long) { return 1; }
  int caller() { return h(0); }
  template<class T> int h(T);
  /*P*/
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller() != 1; }
",
    },
];

/// WP-4783: Valid function-template redeclaration reorders (no defaults,
/// multi-param/NTTP/`auto`/pack/TTP/trailing-return, valid template defaults,
/// and placed moves keeping function-parameter defaults on the first
/// declaration) certify across plain respell and all declarator forms, and the
/// applied edits compile and run under clang 19 and 22.
#[test]
fn wp4783_valid_fn_template_reorders_certify_and_run() {
    let scratch = Scratch::new();
    for case in VALID_FN_TEMPLATE_CASES {
        let file = scratch.write(&format!("wp4783-valid-{}.cpp", case.label), case.source);
        for compat in [19, 22] {
            let outputs = parse_at_compat(&file, case.source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_member(ast, n_decl, "h", case.target_nth);
                let paste_off = case.source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(n_ns, target)],
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(target, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap_or_else(|r| panic!("{} with_placements c{compat}: {r:?}", case.label));
                let plain = respell_admissible(&placed, def_id, 1, n_ns, false)
                    .unwrap_or_else(|r| panic!("{} placed c{compat}: plain {r:?}", case.label));
                assert_eq!(spell(ast, &plain, false), "N::");
                let mut outs = Vec::new();
                let cut_start = case
                    .source
                    .match_indices(case.moved_text)
                    .nth(case.moved_occ)
                    .map_or_else(|| panic!("{}: moved_text not found", case.label), |(i, _)| i);
                for form in FORMS {
                    let edit =
                        respell_namespace_declarator_admissible(&placed, def_id, 1, n_ns, form)
                            .unwrap_or_else(|r| {
                                panic!("{} placed c{compat} {form:?}: {r:?}", case.label)
                            });
                    let mut edits =
                        apply_declarator_form(fe, case.source, &edit, form, "N::g", "N::".len());
                    edits.push((cut_start..cut_start + case.moved_text.len(), String::new()));
                    edits.push((paste_off..paste_off, format!("{} ", case.moved_text)));
                    outs.push((
                        format!("{}-{form:?}", case.label),
                        apply_edits(case.source, edits),
                    ));
                }
                if case.also_unplaced {
                    let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                    let plain_u = respell_admissible(&unplaced, def_id, 1, n_ns, false)
                        .unwrap_or_else(|r| {
                            panic!("{} unplaced c{compat}: plain {r:?}", case.label)
                        });
                    assert_eq!(spell(ast, &plain_u, false), "N::");
                    for form in FORMS {
                        respell_namespace_declarator_admissible(&unplaced, def_id, 1, n_ns, form)
                            .unwrap_or_else(|r| {
                                panic!("{} unplaced c{compat} {form:?}: {r:?}", case.label)
                            });
                    }
                }
                outs
            });
            for (tag, edited) in &outputs {
                clang_compile_and_run(&scratch, tag, edited, compat);
            }
        }
    }
}

struct HazardRefusalCase {
    label: &'static str,
    target_name: &'static str,
    target_nth: usize,
    remove_target: bool,
    source: &'static str,
    edited: &'static str,
}

const DEFAULT_AND_REACH_HAZARD_CASES: &[HazardRefusalCase] = &[
    HazardRefusalCase {
        label: "dup-fn-default-arg",
        target_name: "h",
        target_nth: 0,
        remove_target: false,
        source: "\
namespace N {
  /*P*/
  template<class T> void h(T, int = 1);
  template<class T> void h(T, int);
  void g();
}
void N::g() {}
",
        edited: "\
namespace N {
  template<class T> void h(T, int = 1);
  template<class T> void h(T, int = 1);
  template<class T> void h(T, int);
  void g();
}
void N::g() {}
",
    },
    HazardRefusalCase {
        label: "fn-default-pushed-past-first-decl",
        target_name: "h",
        target_nth: 1,
        remove_target: true,
        source: "\
namespace N {
  /*P*/
  template<class T> void h(T, int = 1);
  template<class T> void h(T, int);
  void g();
}
void N::g() {}
",
        edited: "\
namespace N {
  template<class T> void h(T, int);
  template<class T> void h(T, int = 1);
  void g();
}
void N::g() {}
",
    },
    HazardRefusalCase {
        label: "dup-template-default-arg",
        target_name: "h",
        target_nth: 0,
        remove_target: false,
        source: "\
namespace N {
  /*P*/
  template<class T = int> void h(T);
  template<class T> void h(T);
  void g();
}
void N::g() {}
",
        edited: "\
namespace N {
  template<class T = int> void h(T);
  template<class T = int> void h(T);
  template<class T> void h(T);
  void g();
}
void N::g() {}
",
    },
    HazardRefusalCase {
        label: "tmpl-default-moved-past-use",
        target_name: "h",
        target_nth: 0,
        remove_target: true,
        source: "\
namespace N {
  template<class T = int> int h() { return int(sizeof(T)); }
  template<class T> int h();
  int caller() { return h(); }
  /*P*/
  void g();
}
void N::g() {}
",
        edited: "\
namespace N {
  template<class T> int h();
  int caller() { return h(); }
  template<class T = int> int h() { return int(sizeof(T)); }
  void g();
}
void N::g() {}
",
    },
    HazardRefusalCase {
        label: "fn-default-moved-past-use",
        target_name: "h",
        target_nth: 0,
        remove_target: true,
        source: "\
namespace N {
  template<class T> int h(T x, int y = 1) { return int(x) + y; }
  template<class T> int h(T, int);
  int caller() { return h(41); }
  /*P*/
  void g();
}
void N::g() {}
",
        edited: "\
namespace N {
  template<class T> int h(T, int);
  int caller() { return h(41); }
  template<class T> int h(T x, int y = 1) { return int(x) + y; }
  void g();
}
void N::g() {}
",
    },
];

/// WP-4783 refusal controls (`[dcl.fct.default]/4`, `[temp.param]/12`,
/// `[over.match.viable]`): duplicate default function/template arguments,
/// pushing a function-template default onto a later redeclaration, and moving
/// a supplying default declaration past a call site all stay strictly refused
/// (placed and unplaced) and are rejected by clang 19 and 22.
#[test]
fn wp4783_default_and_reachability_hazards_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    for case in DEFAULT_AND_REACH_HAZARD_CASES {
        let file = scratch.write(&format!("wp4783-haz-{}.cpp", case.label), case.source);
        for compat in [19, 22] {
            clang_must_reject(&scratch, case.label, case.edited, compat);
            parse_at_compat(&file, case.source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_member(ast, n_decl, case.target_name, case.target_nth);
                let paste_off = case.source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let rm = [(n_ns, target)];
                let cf = NsCounterfactual {
                    remove: if case.remove_target { &rm } else { &[] },
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(target, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_refuse(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{} placed c{compat}", case.label),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            });
        }
    }
}

/// WP-4783 soundness controls (`[temp.over.link]/4,6`):
/// - Function template return-type, NTTP-type (including const-qualified
///   typedefs peeled by NTTP adjustment), and TTP-inner-NTTP-type aliases
///   in `ΔNames` refuse regrouping;
/// - Constrained function templates (`requires`-clauses, concept type
///   constraints), deduced `auto` return types, and dependent member types
///   stay fail-closed refused.
#[test]
fn wp4783_signature_rebind_and_constraint_hazards_refuse() {
    let scratch = Scratch::new();

    // 1. Return-type / NTTP / const-NTTP / TTP-inner-NTTP typedef in ΔNames:
    //    moving `A::Alias` into `N` changes whether the two function templates
    //    in `N` declare one entity or two overloads (`[temp.over.link]/4,6`).
    let rebind_cases = [
        (
            "ret-type-rebind",
            "using R = int;\n\
             namespace A { using R = double; }\n\
             namespace N {\n\
               /*P*/\n\
               template<class T> R h(T);\n\
               template<class T> int h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
            "R",
        ),
        (
            "nttp-type-rebind",
            "using I = int;\n\
             namespace A { using I = long; }\n\
             namespace N {\n\
               /*P*/\n\
               template<I V> void h();\n\
               template<int V> void h();\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
            "I",
        ),
        (
            "const-nttp-typedef-rebind",
            "using CI = const int;\n\
             namespace A { using CI = const long; }\n\
             namespace N {\n\
               /*P*/\n\
               template<CI V> void h();\n\
               template<int V> void h();\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
            "CI",
        ),
        (
            "ttp-inner-nttp-rebind",
            "using I = int;\n\
             namespace A { using I = long; }\n\
             namespace N {\n\
               /*P*/\n\
               template<template<I> class TT> void h();\n\
               template<template<int> class TT> void h();\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
            "I",
        ),
    ];
    for (label, src, alias_name) in rebind_cases {
        let file = scratch.write(&format!("wp4783-rebind-{label}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let a_decl = ns(ast, &["A"]);
                let n_decl = ns(ast, &["N"]);
                let a_ns = NsRef::Real(a_decl);
                let n_ns = NsRef::Real(n_decl);
                let alias_d = nth_member(ast, a_decl, alias_name, 0);
                let h1 = nth_member(ast, n_decl, "h", 1);
                let paste_off = src.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(a_ns, alias_d), (n_ns, h1)],
                    add: &[(n_ns, alias_d), (n_ns, h1)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(alias_d, paste_loc), (h1, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_refuse(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{label} placed c{compat}"),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{label} unplaced c{compat}"),
                );
            });
        }
    }
}

/// WP-4783 soundness controls: constrained function templates
/// (`requires`-clauses, concept type-constraints), deduced `auto` return types,
/// and dependent member types stay fail-closed refused (placed and unplaced).
#[test]
fn wp4783_constrained_and_dependent_fn_templates_refuse() {
    let scratch = Scratch::new();
    let fail_closed_cases = [
        (
            "head-requires",
            "template<class T> concept C = true;\n\
             namespace N {\n\
               /*P*/\n\
               template<class T> requires C<T> void h(T);\n\
               template<class T> requires C<T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
        (
            "trailing-requires",
            "template<class T> concept C = true;\n\
             namespace N {\n\
               /*P*/\n\
               template<class T> void h(T) requires C<T>;\n\
               template<class T> void h(T) requires C<T>;\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
        (
            "type-constraint",
            "template<class T> concept C = true;\n\
             namespace N {\n\
               /*P*/\n\
               template<C T> void h(T);\n\
               template<C T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
        (
            "deduced-auto-return",
            "namespace N {\n\
               /*P*/\n\
               template<class T> auto h(T);\n\
               template<class T> auto h(T x) { return x; }\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
        (
            "dependent-member-type",
            "namespace N {\n\
               /*P*/\n\
               template<class T> void h(typename T::type);\n\
               template<class T> void h(typename T::type);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ];
    for (label, src) in fail_closed_cases {
        let file = scratch.write(&format!("wp4783-fc-{label}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let h1 = nth_member(ast, n_decl, "h", 1);
                let paste_off = src.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(n_ns, h1)],
                    add: &[(n_ns, h1)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(h1, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_refuse(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{label} placed c{compat}"),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{label} unplaced c{compat}"),
                );
            });
        }
    }
}

fn assert_all_forms_no_evidence(
    session: &RequalSession<'_, '_>,
    def_id: kiln_ast::written_refs::WrittenRefId,
    n_ns: NsRef,
    ctx: &str,
) {
    assert_eq!(
        respell_admissible(session, def_id, 1, n_ns, false),
        Err(RequalReason::NoEvidence),
        "{ctx}: plain must refuse with NoEvidence"
    );
    for form in FORMS {
        assert_eq!(
            respell_namespace_declarator_admissible(session, def_id, 1, n_ns, form),
            Err(RequalReason::NoEvidence),
            "{ctx}: {form:?} must refuse with NoEvidence"
        );
    }
}

fn clang_run_exit_code(scratch: &Scratch, label: &str, source: &str, compat: u8) -> Option<i32> {
    let path = scratch.write(&format!("wp4783-rc-{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    Command::new(&exe).status().unwrap().code()
}

const MOVED_DEF_AND_PRIMARY_CASES: &[(&str, usize, &str, Option<&str>)] = &[
    (
        "constexpr-def-moved-past-const-eval",
        1,
        "namespace N {\n\
           template<class T> constexpr int h(T);\n\
           template<class T> constexpr int h(T) { return 1; }\n\
           constexpr int x = h(0);\n\
           /*P*/\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        Some(
            "namespace N {\n\
               template<class T> constexpr int h(T);\n\
               constexpr int x = h(0);\n\
               template<class T> constexpr int h(T) { return 1; }\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ),
    (
        "sole-primary-moved-past-qualified-friend",
        0,
        "namespace N {\n\
           template<class T> void h(T);\n\
           struct S { template<class T> friend void N::h(T); };\n\
           /*P*/\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        Some(
            "namespace N {\n\
               struct S { template<class T> friend void N::h(T); };\n\
               template<class T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ),
    (
        "earliest-of-two-moved-past-qualified-friend",
        0,
        "namespace N {\n\
           template<class T> void h(T);\n\
           struct S { template<class T> friend void N::h(T); };\n\
           template<class T> void h(T);\n\
           /*P*/\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        Some(
            "namespace N {\n\
               struct S { template<class T> friend void N::h(T); };\n\
               template<class T> void h(T);\n\
               template<class T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ),
    (
        "earliest-of-two-moved-past-explicit-spec",
        0,
        "namespace N {\n\
           template<class T> void h(T);\n\
           template<> void h<int>(int) {}\n\
           template<class T> void h(T);\n\
           /*P*/\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        Some(
            "namespace N {\n\
               template<> void h<int>(int) {}\n\
               template<class T> void h(T);\n\
               template<class T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ),
    (
        "earliest-of-two-moved-past-call",
        0,
        "namespace N {\n\
           template<class T> void h(T);\n\
           void u() { h(0); }\n\
           template<class T> void h(T) {}\n\
           /*P*/\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        Some(
            "namespace N {\n\
               void u() { h(0); }\n\
               template<class T> void h(T) {}\n\
               template<class T> void h(T);\n\
               void g();\n\
             }\n\
             void N::g() {}\n",
        ),
    ),
    (
        "benign-definition-moved-keeps-no-evidence",
        2,
        "namespace N {\n\
           /*P*/\n\
           template<class T> int h(T);\n\
           template<class T> int h(T);\n\
           template<class T> int h(T x) { return int(x); }\n\
           void g();\n\
         }\n\
         void N::g() {}\n",
        None,
    ),
];

/// WP-4783: Moving a function-template definition (even benign or `constexpr`
/// moved past constant evaluation), moving a sole primary past a qualified
/// friend, or moving the earliest declaration past an intervening use
/// (qualified friend, explicit specialization, or call) must refuse with
/// `NoEvidence` (both placed and unplaced), and clang 19/22 reject the broken
/// edits.
#[test]
fn wp4783_moved_definitions_sole_primaries_and_uncovered_uses_refuse() {
    let scratch = Scratch::new();
    for &(label, nth, src, edited_reject) in MOVED_DEF_AND_PRIMARY_CASES {
        let file = scratch.write(&format!("wp4783-narrow-{label}.cpp"), src);
        for compat in [19, 22] {
            if let Some(edited) = edited_reject {
                clang_must_reject(&scratch, label, edited, compat);
            }
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_member(ast, n_decl, "h", nth);
                let paste_off = src.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(n_ns, target)],
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(target, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_no_evidence(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{label} placed c{compat}"),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_no_evidence(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{label} unplaced c{compat}"),
                );
            });
        }
    }
}

const MOVED_DEF_BODY_REBIND_CASES: &[(&str, &str, &str)] = &[
    (
        "def-body-nondependent-call-rebind",
        "namespace N {\n\
           int k(long) { return 1; }\n\
           /*P*/\n\
           template<class T> int h(T);\n\
           int k(int) { return 2; }\n\
           template<class T> int h(T) { return k(0); }\n\
           void g();\n\
         }\n\
         void N::g() {}\n\
         int main() { N::g(); return N::h(0); }\n",
        "namespace N {\n\
           int k(long) { return 1; }\n\
           template<class T> int h(T) { return k(0); }\n\
           template<class T> int h(T);\n\
           int k(int) { return 2; }\n\
           void g();\n\
         }\n\
         void N::g() {}\n\
         int main() { N::g(); return N::h(0); }\n",
    ),
    (
        "def-body-dependent-call-rebind",
        "namespace N {\n\
           int k(long) { return 1; }\n\
           /*P*/\n\
           template<class T> int h(T);\n\
           int k(int) { return 2; }\n\
           template<class T> int h(T t) { return k(t); }\n\
           void g();\n\
         }\n\
         void N::g() {}\n\
         int main() { N::g(); return N::h(0); }\n",
        "namespace N {\n\
           int k(long) { return 1; }\n\
           template<class T> int h(T t) { return k(t); }\n\
           template<class T> int h(T);\n\
           int k(int) { return 2; }\n\
           void g();\n\
         }\n\
         void N::g() {}\n\
         int main() { N::g(); return N::h(0); }\n",
    ),
];

/// WP-4783: Moving a function-template definition across an overload rebinds
/// both non-dependent (`k(0)`) and dependent (`k(t)`) unqualified calls inside
/// its body (confirmed by clang 19/22 silent exit-code change `2 -> 1`), and
/// must refuse with `NoEvidence` (placed and unplaced).
#[test]
fn wp4783_moved_definition_body_rebind_refuses_and_clang_changes_runtime() {
    let scratch = Scratch::new();
    for &(label, src, edited) in MOVED_DEF_BODY_REBIND_CASES {
        let file = scratch.write(&format!("wp4783-body-{label}.cpp"), src);
        for compat in [19, 22] {
            if let (Some(orig_rc), Some(edit_rc)) = (
                clang_run_exit_code(&scratch, &format!("{label}-orig"), src, compat),
                clang_run_exit_code(&scratch, &format!("{label}-edit"), edited, compat),
            ) {
                assert_eq!(orig_rc, 2, "{label} c{compat} orig exit");
                assert_eq!(edit_rc, 1, "{label} c{compat} edit exit (silent rebind)");
            }
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_member(ast, n_decl, "h", 1);
                let paste_off = src.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(n_ns, target)],
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(target, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_no_evidence(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{label} placed c{compat}"),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_no_evidence(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{label} unplaced c{compat}"),
                );
            });
        }
    }
}

struct GainedRegionCaptureCase {
    label: &'static str,
    target_nth: usize,
    source: &'static str,
    edited: &'static str,
}

const GAINED_REGION_CAPTURE_CASES: &[GainedRegionCaptureCase] = &[
    GainedRegionCaptureCase {
        label: "unqualified-call-in-namespace",
        target_nth: 2,
        source: "\
namespace N {
  int h(long) { return 1; }
  /*P*/
  int caller() { return h(0); }
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
        edited: "\
namespace N {
  int h(long) { return 1; }
  template<class T> int h(T);
  int caller() { return h(0); }
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
    },
    GainedRegionCaptureCase {
        label: "qualified-call-between-reopenings",
        target_nth: 2,
        source: "\
namespace N {
  int h(long) { return 1; }
  /*P*/
}
int caller() { return N::h(0); }
namespace N {
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return caller(); }
",
        edited: "\
namespace N {
  int h(long) { return 1; }
  template<class T> int h(T);
}
int caller() { return N::h(0); }
namespace N {
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return caller(); }
",
    },
    GainedRegionCaptureCase {
        label: "earliest-moved-earlier-past-call",
        target_nth: 1,
        source: "\
namespace N {
  int h(long) { return 1; }
  /*P*/
  int caller() { return h(0); }
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
        edited: "\
namespace N {
  int h(long) { return 1; }
  template<class T> int h(T);
  int caller() { return h(0); }
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
    },
    GainedRegionCaptureCase {
        label: "partial-ordering-call-capture",
        target_nth: 1,
        source: "\
namespace N {
  template<class T> int h(T) { return 1; }
  /*P*/
  int caller() { int i = 0; return h(&i); }
  template<class T> int h(T*);
  template<class T> int h(T*) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
        edited: "\
namespace N {
  template<class T> int h(T) { return 1; }
  template<class T> int h(T*);
  int caller() { int i = 0; return h(&i); }
  template<class T> int h(T*) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return N::caller(); }
",
    },
    GainedRegionCaptureCase {
        label: "using-decl-in-other-namespace",
        target_nth: 2,
        source: "\
namespace N {
  int h(long) { return 1; }
  /*P*/
}
namespace M {
  using N::h;
  int caller() { return h(0); }
}
namespace N {
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return M::caller(); }
",
        edited: "\
namespace N {
  int h(long) { return 1; }
  template<class T> int h(T);
}
namespace M {
  using N::h;
  int caller() { return h(0); }
}
namespace N {
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return M::caller(); }
",
    },
    GainedRegionCaptureCase {
        label: "using-decl-only-in-gained-region",
        target_nth: 2,
        source: "\
namespace N {
  int h(long) { return 1; }
  /*P*/
}
namespace M {
  using N::h;
}
namespace N {
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return M::h(0); }
",
        edited: "\
namespace N {
  int h(long) { return 1; }
  template<class T> int h(T);
}
namespace M {
  using N::h;
}
namespace N {
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return M::h(0); }
",
    },
    GainedRegionCaptureCase {
        label: "adl-call-between-reopenings",
        target_nth: 2,
        source: "\
namespace N {
  struct Base {};
  struct Tag : Base {};
  int h(const Base&) { return 1; }
  /*P*/
}
int caller() { return h(N::Tag{}); }
namespace N {
  template<class T> int h(T);
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return caller(); }
",
        edited: "\
namespace N {
  struct Base {};
  struct Tag : Base {};
  int h(const Base&) { return 1; }
  template<class T> int h(T);
}
int caller() { return h(N::Tag{}); }
namespace N {
  template<class T> int h(T);
  template<class T> int h(T) { return 2; }
  void g();
}
void N::g() {}
int main() { N::g(); return caller(); }
",
    },
];

/// WP-4783: Moving a non-defining function-template redeclaration earlier over
/// any lookup of its name (unqualified call in `N`, qualified `N::h` between
/// reopenings, moving earliest decl past a call, partial ordering, `using N::h`
/// in another namespace, or an ADL call reaching `N`) silently rebinds the
/// lookup (confirmed by clang 19/22 exit-code change `1 -> 2`) and must refuse
/// with `NoEvidence` (placed and unplaced).
#[test]
fn wp4783_gained_region_lookup_capture_refuses_and_clang_rebinds() {
    let scratch = Scratch::new();
    for case in GAINED_REGION_CAPTURE_CASES {
        let file = scratch.write(&format!("wp4783-gain-{}.cpp", case.label), case.source);
        for compat in [19, 22] {
            if let (Some(orig_rc), Some(edit_rc)) = (
                clang_run_exit_code(&scratch, &format!("{}-orig", case.label), case.source, compat),
                clang_run_exit_code(&scratch, &format!("{}-edit", case.label), case.edited, compat),
            ) {
                assert_eq!(orig_rc, 1, "{} c{compat} orig exit", case.label);
                assert_eq!(edit_rc, 2, "{} c{compat} edit exit (silent capture)", case.label);
            }
            parse_at_compat(&file, case.source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let target = nth_member(ast, n_decl, "h", case.target_nth);
                let paste_off = case.source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let cf = NsCounterfactual {
                    remove: &[(n_ns, target)],
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let placements = [(target, paste_loc)];
                let placed = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &placements,
                )
                .unwrap();
                assert_all_forms_no_evidence(
                    &placed,
                    def_id,
                    n_ns,
                    &format!("{} placed c{compat}", case.label),
                );
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_no_evidence(
                    &unplaced,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            });
        }
    }
}

fn measure_fn_template_reorder_steps(scratch: &Scratch, count: usize) -> (u64, u128) {
    let mut source = String::from("namespace N {\n  /*P*/\n");
    for i in 0..count {
        let _ = writeln!(source, "  template<class T, int K> void f{i}(T);");
        let _ = writeln!(source, "  template<class T, int K> void f{i}(T);");
        let _ = writeln!(source, "  template<class T, int K> void f{i}(T) {{}}");
    }
    source.push_str("  void g();\n}\nvoid N::g() {}\n");
    let file = scratch.write(&format!("wp4783-scale-{count}.cpp"), &source);
    parse_at_compat(&file, &source, 22, |fe, _, _| {
        let ast = fe.ast;
        let n_decl = ns(ast, &["N"]);
        let n_ns = NsRef::Real(n_decl);
        let mut remove = Vec::with_capacity(count);
        let mut add = Vec::with_capacity(count);
        let mut seen_first = std::collections::HashSet::with_capacity(count);
        for d in ast.members(n_decl) {
            if ast.decls.get(d).kind() == DeclKind::FunctionTemplate {
                let first = ast.first(d);
                if d != first && seen_first.insert(first) {
                    remove.push((n_ns, d));
                    add.push((n_ns, d));
                }
            }
        }
        assert_eq!(remove.len(), count);
        let def_id = row(fe, source.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };
        let _ = view_steps();
        let t0 = Instant::now();
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let plain = respell_admissible(&session, def_id, 1, n_ns, false)
            .unwrap_or_else(|r| panic!("scale K={count}: {r:?}"));
        let elapsed_ms = t0.elapsed().as_millis();
        let steps = view_steps();
        assert_eq!(spell(ast, &plain, false), "N::");
        (steps, elapsed_ms)
    })
}

/// WP-4783 cost gate (`spec/ast.md` §Cost): reordering `K` distinct
/// 3-redeclaration function templates inside `N` scales linearly in
/// `view_steps` across a 4x increase (`K = 40 -> 160`).
#[test]
fn wp4783_fn_template_reorder_linear_scaling() {
    let scratch = Scratch::new();
    let (s40, ms40) = measure_fn_template_reorder_steps(&scratch, 40);
    let (s160, ms160) = measure_fn_template_reorder_steps(&scratch, 160);
    assert!(s40 >= 40 * 3, "view_steps unexpectedly low for K=40: {s40}");
    assert!(
        s160 * 10 <= s40 * 55,
        "fn-template reorder check appears superlinear across 4x input: \
         K=40 -> {s40} steps ({ms40} ms), K=160 -> {s160} steps ({ms160} ms)"
    );
    eprintln!("wp4783 scale: K=40 -> {s40} steps ({ms40} ms), K=160 -> {s160} steps ({ms160} ms)");
}
