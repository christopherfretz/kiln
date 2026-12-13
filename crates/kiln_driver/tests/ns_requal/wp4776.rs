//! WP-4776:
//! 1. `[temp.param]/12,14` default template argument accumulation,
//!    redefinition, ordering, and friend checks across counterfactual
//!    redeclarations of class, variable, alias, function, out-of-class member,
//!    and friend templates (placed and unplaced).
//! 2. Unplaced-move precision for `validate_unordered_default_args`: kept
//!    declarations remain in original translation-unit order while only added
//!    declarations have unknown insertion positions, so unplaced moves of
//!    defaultless redeclarations certify when kept defaults are valid.

use std::fmt::Write as _;
use std::ops::Range;
use std::process::Command;
use std::time::Instant;

use kiln_ast::ns_lookup::{NamespaceLookupAt, NsCounterfactual, NsRef, view_steps};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorForm, RequalSession, respell_admissible, respell_member_declarator_admissible,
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

fn clang_compile_and_run(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("wp4776-ok-{label}-{compat}.cpp"), source);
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
    let path = scratch.write(&format!("wp4776-reject-{label}-{compat}.cpp"), source);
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

/// Returns the `nth` (0-based, declaration order) member named `name` in `scope`.
fn nth_member(
    ast: &kiln_ast::Ast,
    scope: kiln_ast::DeclId,
    name: &str,
    nth: usize,
) -> kiln_ast::DeclId {
    ast.members(scope)
        .filter(|&d| {
            ast.decls.get(d).name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name}[{nth}]"))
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
            "{ctx} {form:?}: declarator must refuse"
        );
    }
}

#[derive(Clone, Copy)]
enum AddTarget {
    None,
    Tu,
    Ns(&'static str),
}

struct RefuseTemplateCase {
    label: &'static str,
    source: &'static str,
    edited: &'static str,
    /// `Some("N")` to look up in namespace `N`, `None` to look up at TU scope.
    target_scope: Option<&'static str>,
    target_name: &'static str,
    target_nth: usize,
    remove_from_n: bool,
    add_to: AddTarget,
    also_unplaced: bool,
}

fn run_refuse_case(scratch: &Scratch, case: &RefuseTemplateCase) {
    let file = scratch.write(&format!("wp4776-{}.cpp", case.label), case.source);
    for compat in [19, 22] {
        clang_must_reject(scratch, case.label, case.edited, compat);
        parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let scope_decl = case.target_scope.map_or(ast.tu, |s| ns(ast, &[s]));
            let target = nth_member(ast, scope_decl, case.target_name, case.target_nth);
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let remove_arr = [(n_ns, target)];
            let add_arr = match case.add_to {
                AddTarget::None => None,
                AddTarget::Tu => Some([(NsRef::Real(ast.tu), target)]),
                AddTarget::Ns(name) => Some([(NsRef::Real(ns(ast, &[name])), target)]),
            };
            let cf = NsCounterfactual {
                remove: if case.remove_from_n { &remove_arr } else { &[] },
                add: add_arr.as_ref().map_or(&[][..], |a| &a[..]),
                ..NsCounterfactual::NONE
            };
            if let Some(paste_off) = case.source.find("/*P*/")
                && !matches!(case.add_to, AddTarget::None)
            {
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let places = [(target, paste_loc)];
                let session = RequalSession::with_placements(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &cf,
                    &places,
                )
                .unwrap_or_else(|r| panic!("{}: with_placements {r:?}", case.label));
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} placed c{compat}", case.label),
                );
            } else {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
            if case.also_unplaced {
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                assert_all_forms_refuse(
                    &session,
                    def_id,
                    n_ns,
                    &format!("{} unplaced c{compat}", case.label),
                );
            }
        });
    }
}

const REFUSE_TEMPLATE_CASES: &[RefuseTemplateCase] = &[
    // Required repro 1: class template 2nd moved before 1st
    RefuseTemplateCase {
        label: "cls-reorder-2nd-before-1st-move",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> struct C;\ntemplate<class T, class U = int> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "cls-reorder-2nd-before-1st-add-only",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> struct C;\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "cls-move-1st-after-2nd",
        source: "namespace N {\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\n/*P*/\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> struct C;\ntemplate<class T, class U = int> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "cls-remove-only-1st-orphans-2nd",
        source: "namespace N {\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::None,
        also_unplaced: false,
    },
    RefuseTemplateCase {
        label: "cls-move-1st-to-other-ns-orphans-2nd",
        source: "namespace M { /*P*/ }\nnamespace N {\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace M { template<class T, class U = int> struct C; }\nnamespace N {\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::Ns("M"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "cls-move-2nd-to-other-ns-missing-default",
        source: "namespace M { /*P*/ }\nnamespace N {\ntemplate<class T, class U = int> struct C;\ntemplate<class T = char, class U> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace M { template<class T = char, class U> struct C; }\nnamespace N {\ntemplate<class T, class U = int> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("M"),
        also_unplaced: true,
    },
    // Required repro 2: function template add-only duplicate default
    RefuseTemplateCase {
        label: "fn-template-add-only-dup-default",
        source: "namespace N {\n/*P*/\ntemplate<class T = int> void h(T);\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int> void h(T);\ntemplate<class T = int> void h(T);\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "h",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Required repro 3: class template add-only duplicate default
    RefuseTemplateCase {
        label: "cls-add-only-dup-default",
        source: "namespace N {\n/*P*/\ntemplate<class T = int> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int> struct C;\ntemplate<class T = int> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Variable templates: reverse move, forward move, add-only dup
    RefuseTemplateCase {
        label: "var-reorder-2nd-before-1st",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = int> extern int v;\ntemplate<class T = char, class U> extern int v;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> extern int v;\ntemplate<class T, class U = int> extern int v;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "v",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "var-move-1st-after-2nd",
        source: "namespace N {\ntemplate<class T, class U = int> extern int v;\ntemplate<class T = char, class U> extern int v;\n/*P*/\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> extern int v;\ntemplate<class T, class U = int> extern int v;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "v",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "var-add-only-dup-default",
        source: "namespace N {\n/*P*/\ntemplate<class T = int> extern int v;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int> extern int v;\ntemplate<class T = int> extern int v;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "v",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Alias templates: reverse move, remove-only, add-only dup
    RefuseTemplateCase {
        label: "alias-reorder-2nd-before-1st",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = int> using A = T;\ntemplate<class T = char, class U> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> using A = T;\ntemplate<class T, class U = int> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "A",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "alias-remove-only-1st",
        source: "namespace N {\ntemplate<class T, class U = int> using A = T;\ntemplate<class T = char, class U> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "A",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::None,
        also_unplaced: false,
    },
    RefuseTemplateCase {
        label: "alias-add-only-dup-default",
        source: "namespace N {\n/*P*/\ntemplate<class T = int> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int> using A = T;\ntemplate<class T = int> using A = T;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "A",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Out-of-class member templates (class, variable, function, and global-scope qualified)
    RefuseTemplateCase {
        label: "mem-cls-out-of-class-add-only-dup",
        source: "namespace N {\nstruct S { template<class T, class U = int> struct M; };\n/*P*/\ntemplate<class T = char, class U> struct S::M {};\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\nstruct S { template<class T, class U = int> struct M; };\ntemplate<class T = char, class U> struct S::M {};\ntemplate<class T = char, class U> struct S::M {};\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "M",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "mem-cls-move-owner-after-out-of-class",
        source: "namespace N {\nstruct S { template<class T, class U = int> struct M; };\ntemplate<class T = char, class U> struct S::M {};\n/*P*/\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = char, class U> struct S::M {};\nstruct S { template<class T, class U = int> struct M; };\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "S",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "mem-cls-global-out-of-class-add-only-dup",
        source: "namespace N {\nstruct S { template<class T, class U = int> struct M; };\nvoid g();\n}\n/*P*/\ntemplate<class T = char, class U> struct N::S::M {};\nvoid N::g() {}\n",
        edited: "namespace N {\nstruct S { template<class T, class U = int> struct M; };\nvoid g();\n}\ntemplate<class T = char, class U> struct N::S::M {};\ntemplate<class T = char, class U> struct N::S::M {};\nvoid N::g() {}\n",
        target_scope: None,
        target_name: "M",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Tu,
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "mem-var-out-of-class-add-only-dup",
        source: "namespace N {\nstruct S { template<class T, class U = int> static int v; };\n/*P*/\ntemplate<class T = char, class U> int S::v = 0;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\nstruct S { template<class T, class U = int> static int v; };\ntemplate<class T = char, class U> int S::v = 0;\ntemplate<class T = char, class U> int S::v = 0;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "v",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "mem-fn-out-of-class-add-only-dup",
        source: "namespace N {\nstruct S { template<class T> void m(T); };\n/*P*/\ntemplate<class T = int> void S::m(T) {}\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\nstruct S { template<class T> void m(T); };\ntemplate<class T = int> void S::m(T) {}\ntemplate<class T = int> void S::m(T) {}\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "m",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Friend templates ([temp.param]/12)
    RefuseTemplateCase {
        label: "friend-cls-template-reorder-decl-before-inst",
        source: "namespace N {\n/*P*/\ntemplate<class X> struct S { template<class T = int> friend void h(T) {} };\nS<int> s;\ntemplate<class T> void h(T);\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T> void h(T);\ntemplate<class X> struct S { template<class T = int> friend void h(T) {} };\nS<int> s;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "h",
        target_nth: 0,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "friend-fn-template-add-only-owner-dup",
        source: "namespace N {\n/*P*/\nstruct S { template<class T = int> friend void h(T) {} };\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\nstruct S { template<class T = int> friend void h(T) {} };\nstruct S { template<class T = int> friend void h(T) {} };\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "S",
        target_nth: 0,
        remove_from_n: false,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // NTTP defaults
    RefuseTemplateCase {
        label: "nttp-reorder-2nd-before-1st",
        source: "namespace N {\n/*P*/\ntemplate<int A, int B = 2> struct C;\ntemplate<int A = 1, int B> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<int A = 1, int B> struct C;\ntemplate<int A, int B = 2> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // TTP (template template parameter) defaults
    RefuseTemplateCase {
        label: "ttp-reorder-2nd-before-1st",
        source: "template<class> struct Box {};\nnamespace N {\n/*P*/\ntemplate<template<class> class A, template<class> class B = Box> struct C;\ntemplate<template<class> class A = Box, template<class> class B> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "template<class> struct Box {};\nnamespace N {\ntemplate<template<class> class A = Box, template<class> class B> struct C;\ntemplate<template<class> class A, template<class> class B = Box> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    // Parameter packs (type pack and NTTP pack expansion)
    RefuseTemplateCase {
        label: "pack-type-reorder-2nd-before-1st",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = char, class... Us> struct C;\ntemplate<class T = int, class U, class... Us> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int, class U, class... Us> struct C;\ntemplate<class T, class U = char, class... Us> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
    RefuseTemplateCase {
        label: "pack-nttp-reorder-2nd-before-1st",
        source: "namespace N {\n/*P*/\ntemplate<class T, class U = char, T... Vs> struct C;\ntemplate<class T = int, class U, T... Vs> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        edited: "namespace N {\ntemplate<class T = int, class U, T... Vs> struct C;\ntemplate<class T, class U = char, T... Vs> struct C;\nvoid g();\n}\nvoid N::g() {}\n",
        target_scope: Some("N"),
        target_name: "C",
        target_nth: 1,
        remove_from_n: true,
        add_to: AddTarget::Ns("N"),
        also_unplaced: true,
    },
];

/// `[temp.param]/12,14` (WP-4776): default template argument redefinition,
/// suffix-breaking reorders, removals, out-of-namespace splits, out-of-class
/// member templates, friend templates, NTTP/TTP defaults, and parameter packs
/// all refuse (placed and unplaced) across plain respell and all declarator
/// forms, and both clang 19 and 22 reject every edited TU.
#[test]
fn wp4776_template_default_arg_hazards_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    for case in REFUSE_TEMPLATE_CASES {
        run_refuse_case(&scratch, case);
    }
}

/// Verifies template-default hazards refuse across EVERY edit surface:
/// out-of-line function declarator (plain + all 3 forms), member declarator
/// (all 3 forms), using-declaration, qualified expression reference, and
/// direct `NamespaceLookupAt` lookup (both placed and unplaced).
#[test]
fn wp4776_template_default_hazards_refuse_all_edit_forms() {
    let scratch = Scratch::new();
    let source = "\
namespace N {
/*P*/
template<class T, class U = int> struct C;
template<class T = char, class U> struct C;
struct K { void m(); };
void g();
}
void N::g() {}
void N::K::m() {}
namespace Use {
using N::g;
void caller() { N::g(); }
}
";
    let file = scratch.write("wp4776-all-forms.cpp", source);
    for compat in [19, 22] {
        parse_at_compat(&file, source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let second_c = nth_member(ast, n_decl, "C", 1);
            let cf = NsCounterfactual {
                remove: &[(n_ns, second_c)],
                add: &[(n_ns, second_c)],
                ..NsCounterfactual::NONE
            };
            let paste_off = source.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let places = [(second_c, paste_loc)];

            let def_id = row(fe, source.find("N::g() {}").unwrap() + 3, RefRole::Redecl);
            let mem_id = row(fe, source.find("N::K::m()").unwrap() + 6, RefRole::Redecl);
            let using_id = row(fe, source.find("using N::g;").unwrap() + 9, RefRole::UsingDecl);
            let call_id = row(fe, source.find("{ N::g(); }").unwrap() + 5, RefRole::Expr);

            let sessions = [
                (
                    "placed",
                    RequalSession::with_placements(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &cf,
                        &places,
                    )
                    .unwrap(),
                ),
                ("unplaced", RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf)),
            ];
            for (tag, session) in &sessions {
                assert_all_forms_refuse(session, def_id, n_ns, &format!("def {tag} c{compat}"));
                for form in FORMS {
                    assert!(
                        respell_member_declarator_admissible(session, mem_id, 1, n_ns, form)
                            .is_err(),
                        "member {tag} {form:?} c{compat} must refuse"
                    );
                }
                assert!(
                    respell_admissible(session, using_id, 1, n_ns, false).is_err(),
                    "using {tag} c{compat} must refuse"
                );
                assert!(
                    respell_admissible(session, call_id, 1, n_ns, false).is_err(),
                    "qualified call {tag} c{compat} must refuse"
                );
            }

            // Direct `NamespaceLookupAt` lookup of `C` in `N` also refuses via `added_entries`.
            let c_name = ast.decls.get(second_c).name();
            let lookup_placed =
                NamespaceLookupAt::with_placements(ast, fe.sm, &cf, &places).unwrap();
            assert!(
                lookup_placed.lookup_in_namespace(n_ns, c_name).is_err(),
                "direct placed lookup c{compat} must refuse"
            );
            let lookup_unplaced = NamespaceLookupAt::new(ast, fe.sm, &cf).unwrap();
            assert!(
                lookup_unplaced.lookup_in_namespace(n_ns, c_name).is_err(),
                "direct unplaced lookup c{compat} must refuse"
            );
        });
    }
}

/// F1 unplaced-move precision (WP-4776) for functions: kept declarations stay
/// in original TU order while only added declarations are unordered, so moving
/// a defaultless redeclaration of a function whose defaults accumulate across
/// 2+ kept declarations certifies while moving either defaulted declaration
/// refuses.
#[test]
fn wp4776_unplaced_defaultless_move_precision_function() {
    let scratch = Scratch::new();
    let fn_src = "\
int res = 0;
namespace N {
  void f(int, int, int = 30);
  void f(int, int = 10, int);
  void f(int, int, int);
  void g();
}
void N::f(int a, int b, int c) { res += a + b + c; }
void N::g() { N::f(2); }
int main() { N::g(); return res != 42; }
";
    let fn_file = scratch.write("wp4776-f1-fn.cpp", fn_src);
    for compat in [19, 22] {
        parse_at_compat(&fn_file, fn_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let f0 = nth_member(ast, n_decl, "f", 0);
            let f1 = nth_member(ast, n_decl, "f", 1);
            let f2 = nth_member(ast, n_decl, "f", 2);
            let def_id = row(fe, fn_src.find("N::g()").unwrap() + 3, RefRole::Redecl);

            // Unplaced move of 3rd (defaultless) `f`: MUST CERTIFY!
            let cf_ok = NsCounterfactual {
                remove: &[(n_ns, f2)],
                add: &[(n_ns, f2)],
                ..NsCounterfactual::NONE
            };
            let session_ok = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_ok);
            let plain = respell_admissible(&session_ok, def_id, 1, n_ns, false)
                .unwrap_or_else(|r| panic!("f1 fn unplaced defaultless c{compat}: plain {r:?}"));
            assert_eq!(spell(ast, &plain, false), "N::");
            for form in FORMS {
                respell_namespace_declarator_admissible(&session_ok, def_id, 1, n_ns, form)
                    .unwrap_or_else(|r| {
                        panic!("f1 fn unplaced defaultless c{compat} {form:?}: {r:?}")
                    });
            }

            // Unplaced moves of 1st or 2nd `f` (which carry defaults): MUST REFUSE!
            for (tag, target) in [("f0", f0), ("f1", f1)] {
                let cf_bad = NsCounterfactual {
                    remove: &[(n_ns, target)],
                    add: &[(n_ns, target)],
                    ..NsCounterfactual::NONE
                };
                let session_bad = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_bad);
                assert_all_forms_refuse(
                    &session_bad,
                    def_id,
                    n_ns,
                    &format!("f1 fn unplaced {tag} c{compat}"),
                );
            }
        });

        // Verify all 3 possible placements of the defaultless 3rd `f` compile & run on clang!
        let moved = "  void f(int, int, int);\n";
        let without = fn_src.replacen(moved, "", 1);
        for (tag, anchor) in [
            ("before-1st", "  void f(int, int, int = 30);"),
            ("between-1st-2nd", "  void f(int, int = 10, int);"),
            ("after-2nd", "  void g();"),
        ] {
            let edited = without.replacen(anchor, &format!("{moved}{anchor}"), 1);
            clang_compile_and_run(&scratch, &format!("f1-fn-{tag}"), &edited, compat);
        }
    }
}

/// F1 unplaced-move precision (WP-4776) for templates:
/// - Class, variable, and alias templates with 2 kept default-accumulating
///   declarations + 3rd defaultless declaration certify on unplaced move of
///   the 3rd declaration and refuse on unplaced moves of the 1st or 2nd.
/// - Function-template function-parameter defaults (`[dcl.fct.default]/4`)
///   still refuse on unplaced move of a defaultless redeclaration (could land
///   before the 1st declaration), whereas unplaced remove-only certifies.
#[test]
fn wp4776_unplaced_defaultless_move_precision_templates() {
    let scratch = Scratch::new();
    let tmpl_cases = [
        (
            "cls",
            "C",
            "namespace N {\n\
               template<class T, class U, class V = int> struct C;\n\
               template<class T, class U = char, class V> struct C;\n\
               template<class T, class U, class V> struct C;\n\
               template<class T, class U, class V> struct C { static constexpr int v = 42; };\n\
               void g();\n\
             }\n\
             void N::g() {}\n\
             int main() { N::g(); return N::C<short>::v != 42; }\n",
            "  template<class T, class U, class V> struct C;\n",
            "  template<class T, class U, class V = int> struct C;",
        ),
        (
            "var",
            "v",
            "namespace N {\n\
               template<class T, class U, class V = int> extern int v;\n\
               template<class T, class U = char, class V> extern int v;\n\
               template<class T, class U, class V> extern int v;\n\
               template<class T, class U, class V> int v = 42;\n\
               void g();\n\
             }\n\
             void N::g() {}\n\
             int main() { N::g(); return N::v<short> != 42; }\n",
            "  template<class T, class U, class V> extern int v;\n",
            "  template<class T, class U, class V = int> extern int v;",
        ),
        (
            "alias",
            "A",
            "namespace N {\n\
               template<class T, class U, class V = int> using A = V;\n\
               template<class T, class U = char, class V> using A = V;\n\
               template<class T, class U, class V> using A = V;\n\
               void g();\n\
             }\n\
             void N::g() {}\n\
             int main() { N::g(); N::A<short> x = 42; return x != 42; }\n",
            "  template<class T, class U, class V> using A = V;\n",
            "  template<class T, class U, class V = int> using A = V;",
        ),
    ];
    for (tag, name, src, moved, first_line) in tmpl_cases {
        let file = scratch.write(&format!("wp4776-f1-{tag}.cpp"), src);
        for compat in [19, 22] {
            parse_at_compat(&file, src, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_decl = ns(ast, &["N"]);
                let n_ns = NsRef::Real(n_decl);
                let d0 = nth_member(ast, n_decl, name, 0);
                let d1 = nth_member(ast, n_decl, name, 1);
                let d2 = nth_member(ast, n_decl, name, 2);
                let def_id = row(fe, src.find("N::g()").unwrap() + 3, RefRole::Redecl);

                let cf_ok = NsCounterfactual {
                    remove: &[(n_ns, d2)],
                    add: &[(n_ns, d2)],
                    ..NsCounterfactual::NONE
                };
                let session_ok = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_ok);
                assert!(
                    respell_admissible(&session_ok, def_id, 1, n_ns, false).is_ok(),
                    "f1 {tag} unplaced defaultless c{compat} must certify"
                );
                for form in FORMS {
                    assert!(
                        respell_namespace_declarator_admissible(&session_ok, def_id, 1, n_ns, form)
                            .is_ok(),
                        "f1 {tag} unplaced defaultless {form:?} c{compat} must certify"
                    );
                }

                for (which, target) in [("d0", d0), ("d1", d1)] {
                    let cf_bad = NsCounterfactual {
                        remove: &[(n_ns, target)],
                        add: &[(n_ns, target)],
                        ..NsCounterfactual::NONE
                    };
                    let session_bad =
                        RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_bad);
                    assert_all_forms_refuse(
                        &session_bad,
                        def_id,
                        n_ns,
                        &format!("f1 {tag} unplaced {which} c{compat}"),
                    );
                }
            });
            let without = src.replacen(moved, "", 1);
            let moved_first = without.replacen(first_line, &format!("{moved}{first_line}"), 1);
            clang_compile_and_run(&scratch, &format!("f1-{tag}-before-1st"), &moved_first, compat);
        }
    }
}

/// F1 unplaced-move precision (WP-4776) for function-template function-parameter
/// defaults (`[dcl.fct.default]/4`): an unplaced move of a defaultless
/// redeclaration still refuses (it could land before the 1st declaration),
/// whereas an unplaced remove-only of a defaultless redeclaration certifies.
#[test]
fn wp4776_unplaced_defaultless_move_precision_fn_template() {
    let scratch = Scratch::new();
    let tmpl_fn_src = "\
namespace N {
  template<class T> void ft(T, int = 0);
  template<class T> void ft(T, int);
  template<class T> void ft(T, int);
  void g();
}
void N::g() {}
";
    let tmpl_fn_file = scratch.write("wp4776-f1-ft.cpp", tmpl_fn_src);
    for compat in [19, 22] {
        parse_at_compat(&tmpl_fn_file, tmpl_fn_src, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let ft2 = nth_member(ast, n_decl, "ft", 2);
            let def_id = row(fe, tmpl_fn_src.find("N::g()").unwrap() + 3, RefRole::Redecl);

            let cf_move = NsCounterfactual {
                remove: &[(n_ns, ft2)],
                add: &[(n_ns, ft2)],
                ..NsCounterfactual::NONE
            };
            let sess_move = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_move);
            assert_all_forms_refuse(
                &sess_move,
                def_id,
                n_ns,
                &format!("ft unplaced move c{compat}"),
            );

            let cf_rm = NsCounterfactual { remove: &[(n_ns, ft2)], ..NsCounterfactual::NONE };
            let sess_rm = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf_rm);
            assert!(
                respell_admissible(&sess_rm, def_id, 1, n_ns, false).is_ok(),
                "ft unplaced remove-only c{compat} must certify"
            );
            for form in FORMS {
                assert!(
                    respell_namespace_declarator_admissible(&sess_rm, def_id, 1, n_ns, form)
                        .is_ok(),
                    "ft unplaced remove-only {form:?} c{compat} must certify"
                );
            }
        });
    }
}

struct ValidTemplateReorderCase {
    label: &'static str,
    moved_text: &'static str,
    target_name: &'static str,
    target_nth: usize,
    also_unplaced: bool,
    source: &'static str,
}

fn run_valid_template_reorder(scratch: &Scratch, case: &ValidTemplateReorderCase) {
    let file = scratch.write(&format!("wp4776-valid-{}.cpp", case.label), case.source);
    for compat in [19, 22] {
        let compiled = parse_at_compat(&file, case.source, compat, |fe, _, _| {
            let ast = fe.ast;
            let n_decl = ns(ast, &["N"]);
            let n_ns = NsRef::Real(n_decl);
            let target = nth_member(ast, n_decl, case.target_name, case.target_nth);
            let paste_off = case.source.find("/*P*/").unwrap();
            let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
            let def_id = row(fe, case.source.find("N::g()").unwrap() + 3, RefRole::Redecl);
            let cf = NsCounterfactual {
                remove: &[(n_ns, target)],
                add: &[(n_ns, target)],
                ..NsCounterfactual::NONE
            };
            let places = [(target, paste_loc)];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap_or_else(|r| panic!("{}: with_placements {r:?}", case.label));
            let plain = respell_admissible(&session, def_id, 1, n_ns, false)
                .unwrap_or_else(|r| panic!("{} placed c{compat}: plain {r:?}", case.label));
            assert_eq!(spell(ast, &plain, false), "N::");
            let mut outputs = Vec::new();
            for form in FORMS {
                let edit = respell_namespace_declarator_admissible(&session, def_id, 1, n_ns, form)
                    .unwrap_or_else(|r| panic!("{} placed c{compat} {form:?}: {r:?}", case.label));
                let mut edits =
                    apply_declarator_form(fe, case.source, &edit, form, "N::g", "N::".len());
                let cut_start = case.source.find(case.moved_text).unwrap();
                edits.push((cut_start..cut_start + case.moved_text.len(), String::new()));
                edits.push((paste_off..paste_off, format!("{} ", case.moved_text)));
                outputs.push((format!("{}-{form:?}", case.label), apply_edits(case.source, edits)));
            }
            if case.also_unplaced {
                let unplaced = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let plain_u = respell_admissible(&unplaced, def_id, 1, n_ns, false)
                    .unwrap_or_else(|r| panic!("{} unplaced c{compat}: plain {r:?}", case.label));
                assert_eq!(spell(ast, &plain_u, false), "N::");
                for form in FORMS {
                    respell_namespace_declarator_admissible(&unplaced, def_id, 1, n_ns, form)
                        .unwrap_or_else(|r| {
                            panic!("{} unplaced c{compat} {form:?}: {r:?}", case.label)
                        });
                }
            }
            outputs
        });
        for (tag, edited) in &compiled {
            clang_compile_and_run(scratch, tag, edited, compat);
        }
    }
}

const VALID_TEMPLATE_REORDER_CASES: &[ValidTemplateReorderCase] = &[
    ValidTemplateReorderCase {
        label: "cls-2nd-stays-after-1st",
        moved_text: "template<class T = char, class U> struct C;",
        target_name: "C",
        target_nth: 1,
        also_unplaced: false,
        source: "namespace N {\n  template<class T, class U = int> struct C;\n  /*P*/\n  template<class T = char, class U> struct C;\n  template<class T, class U> struct C { static constexpr int v = sizeof(T) + sizeof(U); };\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); return N::C<>::v != (sizeof(char) + sizeof(int)); }\n",
    },
    ValidTemplateReorderCase {
        label: "cls-plain-before-default",
        moved_text: "template<class T, class U> struct C;",
        target_name: "C",
        target_nth: 1,
        also_unplaced: true,
        source: "namespace N {\n  /*P*/\n  template<class T, class U = int> struct C;\n  template<class T, class U> struct C;\n  template<class T, class U> struct C { static constexpr int v = 42; };\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); return N::C<char>::v != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "var-2nd-stays-after-1st",
        moved_text: "template<class T = char, class U> extern int v;",
        target_name: "v",
        target_nth: 1,
        also_unplaced: false,
        source: "namespace N {\n  template<class T, class U = int> extern int v;\n  /*P*/\n  template<class T = char, class U> extern int v;\n  template<class T, class U> int v = 42;\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); return N::v<> != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "alias-2nd-stays-after-1st",
        moved_text: "template<class T = char, class U> using A = U;",
        target_name: "A",
        target_nth: 1,
        also_unplaced: false,
        source: "namespace N {\n  template<class T, class U = int> using A = U;\n  /*P*/\n  template<class T = char, class U> using A = U;\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); N::A<> x = 42; return x != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "fn-template-single-decl-with-default",
        moved_text: "template<class T = long> int h(T x) { return int(x); }",
        target_name: "h",
        target_nth: 0,
        also_unplaced: true,
        source: "namespace N {\n  /*P*/\n  void g();\n  template<class T = long> int h(T x) { return int(x); }\n}\nvoid N::g() {}\nint main() { N::g(); return N::h(42) != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "fn-template-non-trailing-default-single-decl",
        moved_text: "template<class T = char, class U> int h(U x) { return int(sizeof(T)) + x; }",
        target_name: "h",
        target_nth: 0,
        // `N::h(41)` relies on the default `T = char` that only the moved
        // declaration supplies; with its placement unknown, WP-4777's
        // default-argument reachability check fails closed (NoEvidence).
        also_unplaced: false,
        source: "namespace N {\n  /*P*/\n  void g();\n  template<class T = char, class U> int h(U x) { return int(sizeof(T)) + x; }\n}\nvoid N::g() {}\nint main() { N::g(); return N::h(41) != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "pack-plain-before-default",
        moved_text: "template<class T, class U, class... Us> struct C;",
        target_name: "C",
        target_nth: 1,
        also_unplaced: true,
        source: "namespace N {\n  /*P*/\n  template<class T, class U = int, class... Us> struct C;\n  template<class T, class U, class... Us> struct C;\n  template<class T, class U, class... Us> struct C { static constexpr int v = 42; };\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); return N::C<char>::v != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "mem-cls-owner-stays-before-out-of-class",
        moved_text: "struct S { template<class T, class U = int> struct M; };",
        target_name: "S",
        target_nth: 0,
        also_unplaced: false,
        source: "namespace N {\n  /*P*/\n  struct S { template<class T, class U = int> struct M; };\n  template<class T = char, class U> struct S::M { static constexpr int v = 42; };\n  void g();\n}\nvoid N::g() {}\nint main() { N::g(); return N::S::M<>::v != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "sole-friend-fn-template-move",
        moved_text: "struct S { template<class T = long> friend int h(S, T x) { return int(x); } };",
        target_name: "S",
        target_nth: 0,
        also_unplaced: true,
        source: "namespace N {\n  /*P*/\n  void g();\n  struct S { template<class T = long> friend int h(S, T x) { return int(x); } };\n}\nvoid N::g() {}\nint main() { N::g(); N::S s; return h(s, 42) != 42; }\n",
    },
    ValidTemplateReorderCase {
        label: "defaultless-friend-fn-template-move-owner",
        moved_text: "struct S { template<class T> friend int h(S, T x) { return x; } };",
        target_name: "S",
        target_nth: 1,
        also_unplaced: true,
        source: "namespace N {\n  struct S;\n  template<class T = int> int h(S, T);\n  /*P*/\n  void g();\n  struct S { template<class T> friend int h(S, T x) { return x; } };\n}\nvoid N::g() {}\nint main() { N::g(); N::S s; return h(s, 42) != 42; }\n",
    },
];

/// `[temp.param]/12,14` (WP-4776) valid controls: non-breaking template
/// reorders (class, variable, alias, function, parameter-pack, out-of-class
/// member, and sole friend templates — placed and unplaced where valid)
/// certify across plain respell and all declarator forms, and the applied
/// edits compile and run under clang 19 and 22.
#[test]
fn wp4776_valid_template_default_reorders_certify_and_run() {
    let scratch = Scratch::new();
    for case in VALID_TEMPLATE_REORDER_CASES {
        run_valid_template_reorder(&scratch, case);
    }
}

fn measure_carried_member_template_steps(
    scratch: &Scratch,
    classes: usize,
    with_defaults: bool,
) -> (u64, u128) {
    let mut source = String::from("namespace M {\n");
    for i in 0..classes {
        let _ = writeln!(source, "struct S{i} {{");
        for j in 0..20 {
            if with_defaults {
                let _ = writeln!(source, "  template<class T = int> void f{j}(T);");
            } else {
                let _ = writeln!(source, "  template<class T> void f{j}(T);");
            }
        }
        source.push_str("};\n");
    }
    source.push_str("}\nnamespace N { void g(); }\nvoid N::g() {}\n");
    let tag = if with_defaults { "def" } else { "nodef" };
    let file = scratch.write(&format!("wp4776-scale-{tag}-{classes}.cpp"), &source);
    parse_at_compat(&file, &source, 22, |fe, _, _| {
        let ast = fe.ast;
        let m_decl = ns(ast, &["M"]);
        let n_decl = ns(ast, &["N"]);
        let m_ns = NsRef::Real(m_decl);
        let n_ns = NsRef::Real(n_decl);
        let mut remove = Vec::with_capacity(classes);
        let mut add = Vec::with_capacity(classes);
        for d in ast.members(m_decl) {
            if ast.decls.get(d).kind() == kiln_ast::decl::DeclKind::CXXRecord {
                remove.push((m_ns, d));
                add.push((n_ns, d));
            }
        }
        assert_eq!(remove.len(), classes);
        let def_id = row(fe, source.find("N::g()").unwrap() + 3, RefRole::Redecl);
        let cf = NsCounterfactual { remove: &remove, add: &add, ..NsCounterfactual::NONE };
        let _ = view_steps();
        let t0 = Instant::now();
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let plain = respell_admissible(&session, def_id, 1, n_ns, false)
            .unwrap_or_else(|r| panic!("scale {tag} K={classes}: {r:?}"));
        let elapsed_ms = t0.elapsed().as_millis();
        let steps = view_steps();
        assert_eq!(spell(ast, &plain, false), "N::");
        (steps, elapsed_ms)
    })
}

/// WP-4776 F1 cost gate (`spec/ast.md` §Cost): moving `K` classes `M -> N` in
/// one unplaced view, each carrying 20 member templates (both with zero
/// defaults and with defaults on every member template), scales linearly in
/// `view_steps` across a 4x increase (`K = 50 -> 200`), not quadratically.
#[test]
fn wp4776_carried_member_templates_linear_scaling() {
    let scratch = Scratch::new();
    for with_defaults in [false, true] {
        let tag = if with_defaults { "with-defaults" } else { "no-defaults" };
        let (s50, ms50) = measure_carried_member_template_steps(&scratch, 50, with_defaults);
        let (s200, ms200) = measure_carried_member_template_steps(&scratch, 200, with_defaults);
        assert!(s50 >= 50 * 20, "{tag}: view_steps unexpectedly low for K=50: {s50}");
        assert!(
            s200 * 10 <= s50 * 55,
            "{tag}: carried member-template check appears superlinear across 4x input: \
             K=50 -> {s50} steps ({ms50} ms), K=200 -> {s200} steps ({ms200} ms)"
        );
        eprintln!(
            "wp4776 scale ({tag}): K=50 -> {s50} steps ({ms50} ms), K=200 -> {s200} steps ({ms200} ms)"
        );
    }
}
