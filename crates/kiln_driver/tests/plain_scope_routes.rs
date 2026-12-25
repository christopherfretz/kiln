//! Lookup routes for unqualified non-function names found by the plain scope
//! walk at namespace or translation-unit scope, and using-shadow retention on
//! nested-name-specifier (`Nns`) rows (spec/ast.md §18.16.1, WP-5497).

#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{
    QualStep, RefLookup, RefRole, RouteKind, RouteState, UdirPath, WrittenRefId,
};
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{RequalSession, UsingDeclarationRoutes, using_declaration_routes};
use kiln_source::SourceManager;
use scratch::scratch;

const TARGET_AARCH64: &str = "--target=aarch64-unknown-linux-gnu";

fn parse_unit(
    label: &str,
    src: &str,
    std_flag: &str,
    keys: bool,
    extra_files: &[(&str, &str)],
    check: impl FnOnce(&FrontEnd<'_, '_>) + Send,
) {
    let dir = scratch(label);
    for (rel, body) in extra_files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, body).unwrap();
    }
    let main = dir.join("t.cpp");
    std::fs::write(&main, src).unwrap();
    let args = [
        std_flag.to_owned(),
        TARGET_AARCH64.to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-I{}", dir.display()),
        main.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.written_ref_keys = keys;
    let report = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(report.errors, 0, "{label}[keys={keys}]: {:?}", report.first_error);
}

fn line_col(sm: &SourceManager, loc: kiln_source::Loc) -> (u32, u32) {
    let lc = sm.line_col(sm.spelling_loc(loc)).expect("line_col");
    (lc.line, lc.col)
}

fn decl_name(ast: &Ast, d: DeclId) -> String {
    let mut out = String::new();
    kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut out);
    out
}

fn scope_name(ast: &Ast, d: DeclId) -> String {
    if d == ast.tu { "::".to_owned() } else { decl_name(ast, d) }
}

fn find_row(
    ast: &Ast,
    sm: &SourceManager,
    line: u32,
    role: RefRole,
    spelling: &str,
) -> WrittenRefId {
    let matches: Vec<WrittenRefId> = ast
        .written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == role
                && sm.line_col(sm.spelling_loc(r.range.lo)).is_some_and(|lc| lc.line == line)
                && sm.span_text(r.range) == Some(spelling)
        })
        .map(|(id, _)| id)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly 1 row at line {line} role={role:?} spelling={spelling:?}, got {matches:?}"
    );
    matches[0]
}

fn find_rows(
    ast: &Ast,
    sm: &SourceManager,
    line: u32,
    role: RefRole,
    spelling: &str,
) -> Vec<WrittenRefId> {
    ast.written_refs
        .iter()
        .filter(|(_, r)| {
            r.role == role
                && sm.line_col(sm.spelling_loc(r.range.lo)).is_some_and(|lc| lc.line == line)
                && sm.span_text(r.range) == Some(spelling)
        })
        .map(|(id, _)| id)
        .collect()
}

#[track_caller]
fn assert_single_ord_route(
    ast: &Ast,
    id: WrittenRefId,
    want_scope: &str,
    want_found: &str,
    want_udir: bool,
    want_steps: &[&str],
) {
    let refs = &ast.written_refs;
    assert_eq!(refs.route_state(id), RouteState::Complete, "id={id:?} must be Complete");
    let routes = refs.routes(id);
    assert_eq!(routes.len(), 1, "id={id:?}: expected 1 route, got {routes:?}");
    let rt = routes[0];
    let RouteKind::Ordinary { scope, udir, .. } = rt.kind else {
        panic!("id={id:?}: expected Ordinary route, got {:?}", rt.kind);
    };
    assert_eq!(scope_name(ast, scope), want_scope, "id={id:?}: supplying scope mismatch");
    assert_eq!(decl_name(ast, rt.found), want_found, "id={id:?}: route.found mismatch");
    assert_eq!(udir.is_some(), want_udir, "id={id:?}: udir presence mismatch ({udir:?})");
    let got_steps: Vec<String> = refs
        .qual_steps(&rt)
        .iter()
        .map(|s| match *s {
            QualStep::Inline(ns) => format!("inline:{}", decl_name(ast, ns)),
            QualStep::Udir(d) => {
                let (_, nom) = ast.using_directive_scopes(d).expect("using-directive edge");
                format!("udir:{}", decl_name(ast, nom))
            }
            QualStep::AnonRecord(_) => "anon".to_owned(),
        })
        .collect();
    assert_eq!(got_steps, want_steps, "id={id:?}: qual steps mismatch");
}

fn kiln_bin() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_kiln"))
}

fn run_kiln(dir: &Path, args: &[&str]) {
    let out = Command::new(kiln_bin()).current_dir(dir).args(args).output().expect("spawn kiln");
    assert!(
        out.status.success(),
        "kiln {:?} failed:\nstdout:\n{}\nstderr:\n{}",
        args,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins all Group 1 roles across enclosing, nested, global, and included scopes"
)]
fn shape_a_enclosing_nested_global_and_included_all_group1_roles() {
    let inc_body = "AttributeSet from_inc;\nint inc_v = AttributeSet::get();\n";
    let src = "\
struct GlobalS { static int gget(); };
namespace legacy {
  struct AttributeSet { static int get(); };
  template<class T> struct Box { static int val(); Box(T); };
  template<class T> Box(T) -> Box<T>;
  template<template<class> class TT> struct Take {};
  template<class T> concept IsInt = __is_same(T, int);
  using AliasBase = AttributeSet;
  struct RealBase { RealBase(int) {} };
  using BaseAlias = RealBase;

  AttributeSet thing;
  int v = AttributeSet::get();
  Box<int> b(1);
  Box ctad(1);
  Take<Box> tk;
  static_assert(IsInt<int>);
  struct Derived : BaseAlias { Derived() : BaseAlias(1) {} };
  struct DerivedReal : RealBase { DerivedReal() : RealBase(1) {} };
  int fn_body() {
    AttributeSet local_t;
    return AttributeSet::get() + GlobalS::gget();
  }
  struct InsideClass {
    AttributeSet m;
    int cm() { return AttributeSet::get() + GlobalS::gget(); }
  };
  namespace inner {
    AttributeSet nested_t;
    int nested_v = AttributeSet::get();
    GlobalS g;
    int gv = GlobalS::gget();
  }
  #include \"in_ns.inc\"
}
";
    for keys in [false, true] {
        parse_unit("wp5497_shape_a", src, "-std=c++20", keys, &[("in_ns.inc", inc_body)], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            // Direct enclosing namespace: Type, Nns, Template (id, CTAD, TTA), Concept, Base, MemInit
            let t_id = find_row(ast, sm, 12, RefRole::Type, "AttributeSet");
            assert_single_ord_route(ast, t_id, "legacy", "legacy::AttributeSet", false, &[]);
            let n_id = find_row(ast, sm, 13, RefRole::Nns, "AttributeSet");
            assert_single_ord_route(ast, n_id, "legacy", "legacy::AttributeSet", false, &[]);
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 14, RefRole::Template, "Box"),
                "legacy",
                "legacy::Box",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 15, RefRole::Template, "Box"),
                "legacy",
                "legacy::Box",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 16, RefRole::Template, "Take"),
                "legacy",
                "legacy::Take",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 16, RefRole::Template, "Box"),
                "legacy",
                "legacy::Box",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 17, RefRole::Concept, "IsInt"),
                "legacy",
                "legacy::IsInt",
                false,
                &[],
            );
            // Base & MemInit naming a namespace-scope typedef/alias (no injected-class-name)
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 18, RefRole::Base, "BaseAlias"),
                "legacy",
                "legacy::BaseAlias",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 18, RefRole::MemInit, "BaseAlias"),
                "legacy",
                "legacy::BaseAlias",
                false,
                &[],
            );
            // Base naming RealBase gets namespace route; MemInit naming base's injected-class-name stays NotInScope
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 19, RefRole::Base, "RealBase"),
                "legacy",
                "legacy::RealBase",
                false,
                &[],
            );
            let inj_mi = find_row(ast, sm, 19, RefRole::MemInit, "RealBase");
            assert_eq!(ast.written_refs.get(inj_mi).how, RefLookup::Injected);
            assert_eq!(ast.written_refs.route_state(inj_mi), RouteState::NotInScope);

            // From inside function body, class body, nested namespace, and global scope
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 21, RefRole::Type, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 22, RefRole::Nns, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 22, RefRole::Nns, "GlobalS"),
                "::",
                "GlobalS",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 25, RefRole::Type, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 26, RefRole::Nns, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 26, RefRole::Nns, "GlobalS"),
                "::",
                "GlobalS",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 29, RefRole::Type, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 30, RefRole::Nns, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 31, RefRole::Type, "GlobalS"),
                "::",
                "GlobalS",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 32, RefRole::Nns, "GlobalS"),
                "::",
                "GlobalS",
                false,
                &[],
            );

            // Rows from `#include "in_ns.inc"` inside namespace legacy
            let inc_rows: Vec<(RefRole, WrittenRefId)> = ast
                .written_refs
                .iter()
                .filter(|(_, r)| {
                    let lc = sm.line_col(sm.spelling_loc(r.range.lo)).unwrap();
                    sm.file_name(lc.file).ends_with("in_ns.inc")
                        && sm.span_text(r.range) == Some("AttributeSet")
                })
                .map(|(id, r)| (r.role, id))
                .collect();
            assert_eq!(inc_rows.len(), 2, "expected Type + Nns in in_ns.inc");
            for (_, rid) in inc_rows {
                assert_single_ord_route(ast, rid, "legacy", "legacy::AttributeSet", false, &[]);
            }

            // Accessor check: using_declaration_routes now answers Selected (empty chain)
            // on both Type and Nns rows of Shape A (was Unknown(MissingOrigin)).
            for rid in [t_id, n_id] {
                match using_declaration_routes(ast, sm, rid, None) {
                    UsingDeclarationRoutes::Selected { binding, .. } => {
                        assert!(binding.chain.is_empty(), "direct find has empty chain");
                        assert_eq!(decl_name(ast, binding.entity), "legacy::AttributeSet");
                        assert_eq!(decl_name(ast, binding.found), "legacy::AttributeSet");
                    }
                    other => panic!("expected Selected for Shape A, got {other:?}"),
                }
            }
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins Shape B using-shadow retention across all NNS entries"
)]
fn shape_b_nns_using_shadow_at_every_entry_and_accessor_parity() {
    let src = "\
namespace legacy {
  struct AttributeSet {
    struct Inner {};
    template<class T> struct InnerTmpl {};
    static int get();
    int mem() const;
    int field;
  };
  template<class T> struct Box {
    static int val();
    struct Nested {};
  };
  using Alias = AttributeSet;
}
namespace helper {
  using legacy::AttributeSet;
  using legacy::Box;
  using legacy::Alias;
  AttributeSet t;
  int v1 = AttributeSet::get();
  int v2 = Box<int>::val();
  int v3 = Alias::get();
  template<class T> using Ty = typename AttributeSet::Inner;
  struct D1 : AttributeSet::Inner {};
  template<template<class> class> struct Holder {};
  Holder<AttributeSet::InnerTmpl> scanned;
  struct UseMem : AttributeSet {
    using AttributeSet::field;
  };
  int access_via_ns_shadow(UseMem &x) { return x.Alias::mem(); }
  int access_via_injected(UseMem &x) { return x.AttributeSet::mem(); }
  struct WithClassShadow : legacy::AttributeSet {
    using legacy::AttributeSet::Inner;
  };
  struct DerivedClassShadow : WithClassShadow {
    using WithClassShadow::Inner;
    int f(DerivedClassShadow &d) {
      Inner::Inner_unused;
      return 0;
    }
  };
}
int legacy::AttributeSet::mem() const { return 1; }
namespace outer_use {
  using legacy::AttributeSet;
  namespace nested {
    AttributeSet x;
    int y = AttributeSet::get();
  }
}
int qual_use = helper::AttributeSet::get();
int qual_tmpl = helper::Box<int>::val();
";
    // Trim the unused-name line so the unit is completely error-free; test class shadow cleanly.
    let src = src.replace(
        "  struct DerivedClassShadow : WithClassShadow {\n    using WithClassShadow::Inner;\n    int f(DerivedClassShadow &d) {\n      Inner::Inner_unused;\n      return 0;\n    }\n  };",
        "  struct BaseForMem { static int k() { return 1; } };\n  struct DerivedClassShadow : BaseForMem {\n    using BaseAlias = BaseForMem;\n  };\n  struct SubClassShadow : DerivedClassShadow {\n    using DerivedClassShadow::BaseAlias;\n    int f(SubClassShadow &d) { return d.BaseAlias::k() + BaseAlias::k(); }\n  };",
    );
    for keys in [false, true] {
        parse_unit("wp5497_shape_b", &src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // Type row + identifier NNS + template-id NNS + alias NNS + typename NNS + base NNS + scanned NNS
            let type_row = find_row(ast, sm, 19, RefRole::Type, "AttributeSet");
            let id_nns = find_row(ast, sm, 20, RefRole::Nns, "AttributeSet");
            let tmpl_nns = find_row(ast, sm, 21, RefRole::Nns, "Box");
            let alias_nns = find_row(ast, sm, 22, RefRole::Nns, "Alias");
            let typename_nns = find_row(ast, sm, 23, RefRole::Nns, "AttributeSet");
            let base_nns = find_row(ast, sm, 24, RefRole::Nns, "AttributeSet");
            let scanned_nns = find_row(ast, sm, 26, RefRole::Nns, "AttributeSet");
            let mem_ns_shadow = find_row(ast, sm, 30, RefRole::Nns, "Alias");
            let mem_injected = find_row(ast, sm, 31, RefRole::Nns, "AttributeSet");

            for (label, rid) in [
                ("type_row", type_row),
                ("id_nns", id_nns),
                ("typename_nns", typename_nns),
                ("base_nns", base_nns),
                ("scanned_nns", scanned_nns),
            ] {
                let found = refs
                    .get(rid)
                    .found
                    .unwrap_or_else(|| panic!("{label} ({rid:?}): expected UsingShadow in found"));
                assert_eq!(ast.decls.get(found).kind(), DeclKind::UsingShadow, "{label}");
                assert_eq!(decl_name(ast, found), "helper::AttributeSet", "{label}");
                assert_single_ord_route(ast, rid, "helper", "helper::AttributeSet", false, &[]);
                match using_declaration_routes(ast, sm, rid, None) {
                    UsingDeclarationRoutes::Selected { binding, .. } => {
                        assert_eq!(binding.chain.len(), 1, "{label}: expected 1 using-decl step");
                        assert_eq!(
                            decl_name(ast, binding.found),
                            "helper::AttributeSet",
                            "{label}"
                        );
                        assert_eq!(
                            decl_name(ast, binding.entity),
                            "legacy::AttributeSet",
                            "{label}"
                        );
                    }
                    other => {
                        panic!("expected Selected for Shape B {label} ({rid:?}), got {other:?}")
                    }
                }
            }
            // `x.Alias::mem()`: `Alias` is NOT in `UseMem`, so lookup falls through to namespace
            // `helper` and records `helper::Alias` (`UsingShadow`) + `ord(helper->helper::Alias)`.
            let mem_alias_found =
                refs.get(mem_ns_shadow).found.expect("Alias shadow on x.Alias::mem()");
            assert_eq!(ast.decls.get(mem_alias_found).kind(), DeclKind::UsingShadow);
            assert_single_ord_route(ast, mem_ns_shadow, "helper", "helper::Alias", false, &[]);
            // `x.AttributeSet::mem()`: `AttributeSet` IS resolved in `UseMem` (base injected-class-name)
            // by `member_qualifier_first`, so it must NOT receive a namespace route!
            assert_eq!(refs.route_state(mem_injected), RouteState::NotInScope);

            // Template-id NNS `Box<int>::val()`
            let box_found = refs.get(tmpl_nns).found.expect("Box NNS shadow");
            assert_eq!(ast.decls.get(box_found).kind(), DeclKind::UsingShadow);
            assert_single_ord_route(ast, tmpl_nns, "helper", "helper::Box", false, &[]);
            assert!(matches!(
                using_declaration_routes(ast, sm, tmpl_nns, None),
                UsingDeclarationRoutes::Selected { ref binding, .. } if binding.chain.len() == 1
            ));

            // Alias NNS `Alias::get()`
            let alias_found = refs.get(alias_nns).found.expect("Alias NNS shadow");
            assert_eq!(ast.decls.get(alias_found).kind(), DeclKind::UsingShadow);
            assert_single_ord_route(ast, alias_nns, "helper", "helper::Alias", false, &[]);

            // Class-scope using-shadow in `d.BaseAlias::k()` and `BaseAlias::k()` keeps found=shadow
            // and stays NotInScope (never a namespace route!).
            let cls_nns_rows: Vec<WrittenRefId> = ast
                .written_refs
                .iter()
                .filter(|(_, r)| {
                    r.role == RefRole::Nns && sm.span_text(r.range) == Some("BaseAlias")
                })
                .map(|(id, _)| id)
                .collect();
            assert_eq!(cls_nns_rows.len(), 2);
            for rid in cls_nns_rows {
                let f = refs.get(rid).found.expect("class shadow in found");
                assert_eq!(ast.decls.get(f).kind(), DeclKind::UsingShadow);
                assert_eq!(refs.route_state(rid), RouteState::NotInScope);
            }

            let line_of = |needle: &str| -> u32 {
                src.lines()
                    .enumerate()
                    .find_map(|(i, l)| l.contains(needle).then_some(i as u32 + 1))
                    .unwrap_or_else(|| panic!("missing {needle:?}"))
            };
            // Outer-level using-declaration visible in nested namespace
            let outer_t =
                find_row(ast, sm, line_of("AttributeSet x;"), RefRole::Type, "AttributeSet");
            let outer_n = find_row(
                ast,
                sm,
                line_of("int y = AttributeSet::get();"),
                RefRole::Nns,
                "AttributeSet",
            );
            for rid in [outer_t, outer_n] {
                assert_single_ord_route(
                    ast,
                    rid,
                    "outer_use",
                    "outer_use::AttributeSet",
                    false,
                    &[],
                );
            }

            // Qualified NNS through a namespace using-declaration keeps `found=` shadow + qual route
            let q_attr = find_row(ast, sm, line_of("int qual_use ="), RefRole::Nns, "AttributeSet");
            assert_eq!(
                refs.get(q_attr).found.map(|d| decl_name(ast, d)),
                Some("helper::AttributeSet".to_owned())
            );
            assert_eq!(refs.route_state(q_attr), RouteState::Complete);
            let q_box = find_row(ast, sm, line_of("int qual_tmpl ="), RefRole::Nns, "Box");
            assert_eq!(
                refs.get(q_box).found.map(|d| decl_name(ast, d)),
                Some("helper::Box".to_owned())
            );
            assert_eq!(refs.route_state(q_box), RouteState::Complete);
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins lookup filters, hiding, transparent contexts, inline/anon namespaces, redecls, and predeclared entities"
)]
fn lookup_filters_hiding_transparent_inline_anon_and_redecls() {
    let src = "\
namespace N {
  struct S { static int x; };
  struct B {};
}
namespace M {
  using namespace N;
  int S;
  int B;
  int f() { return S::x; }
  struct D : B {};
}
namespace MB {
  using N::B;
  int B();
  struct D : B {};
}
struct stat { static int x; };
int stat(int);
int use_stat() {
  struct stat *p = nullptr;
  (void)p;
  return stat(1) + stat::x;
}
struct DerStat : stat {};

namespace Outer {
  struct HideMe { int a; };
  namespace Inner {
    struct HideMe { int b; };
    HideMe h;
  }
}
namespace AfterUse {
  struct Late { int a; };
  namespace Inner {
    Late before_inner;
    struct Late { int b; };
    Late after_inner;
  }
}
namespace Transparent {
  extern \"C\" {
    struct CRec { int v; };
    extern int cvar;
    enum CEnum { CEVal = 7 };
  }
  extern \"C++\" {
    struct CppRec { int v; };
    int cppvar = 3;
  }
  enum Unscoped { UVal = 5 };
  CRec cr;
  CppRec cppr;
  int use_t() { return cvar + cppvar + CEVal + UVal; }
}
namespace Inl {
  inline namespace v1 {
    struct InlOne { static int f(); };
    inline namespace v2 {
      struct InlTwo { static int g(); };
    }
  }
  inline namespace v1 {
    struct InlReopen {};
  }
  InlOne a;
  int b = InlOne::f();
  InlTwo c;
  int d = InlTwo::g();
  InlReopen e;
}
namespace AnonHost {
  namespace {
    struct AnonS { static int k(); };
    int anon_v = 4;
  }
  AnonS a;
  int b = AnonS::k() + anon_v;
}
namespace Redecl {
  struct Fwd;
  Fwd *p1;
  struct Fwd {};
  Fwd *p2;
  typedef int Td;
  typedef int Td;
  Td tv;
  extern int ev;
  int use_ev1() { return ev; }
  int ev = 9;
  int use_ev2() { return ev; }
}
namespace TParamHide {
  struct T { int x; };
  template<class T> T id(T v) { return v; }
}
namespace TypedefHide {
  struct Tag { int x; };
  namespace Inner {
    typedef int Tag;
    Tag tv;
  }
}
__builtin_va_list g_va;
namespace std {
  enum class align_val_t : unsigned long {};
  class type_info {};
  align_val_t av = static_cast<align_val_t>(8);
  type_info *ti = nullptr;
}
";
    parse_unit("wp5497_filters_transparent_inline", src, "-std=c++20", true, &[], |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let refs = &ast.written_refs;

        // Nns & Base ignore non-types `int S;` / `int B;` and take the udir route to N::S / N::B
        // ([namespace.udir]/2: nearest common enclosing namespace of M and N is `::`).
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 9, RefRole::Nns, "S"),
            "::",
            "N::S",
            true,
            &["udir:N"],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 10, RefRole::Base, "B"),
            "::",
            "N::B",
            true,
            &["udir:N"],
        );
        // Base with using-declaration + hiding function `int B();` recovers shadow
        let mb_base = find_row(ast, sm, 15, RefRole::Base, "B");
        assert_eq!(refs.get(mb_base).found.map(|d| decl_name(ast, d)), Some("MB::B".to_owned()));
        assert_single_ord_route(ast, mb_base, "MB", "MB::B", false, &[]);

        // `struct stat` + `int stat(int)`:
        // - elaborated `struct stat *p` stays NotInScope
        assert_eq!(
            refs.route_state(find_row(ast, sm, 20, RefRole::Type, "stat")),
            RouteState::NotInScope
        );
        // - `stat(1)` names function
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 22, RefRole::Expr, "stat"),
            "::",
            "stat",
            false,
            &[],
        );
        // - `stat::x` (Nns) and `struct DerStat : stat` (Base) ignore `int stat(int)`
        let stat_nns = find_row(ast, sm, 22, RefRole::Nns, "stat");
        assert_eq!(ast.decls.get(refs.get(stat_nns).entity.unwrap()).kind(), DeclKind::CXXRecord);
        assert_single_ord_route(ast, stat_nns, "::", "stat", false, &[]);
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 24, RefRole::Base, "stat"),
            "::",
            "stat",
            false,
            &[],
        );

        // Inner hiding outer & declared-after-use
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 30, RefRole::Type, "HideMe"),
            "Outer::Inner",
            "Outer::Inner::HideMe",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 36, RefRole::Type, "Late"),
            "AfterUse",
            "AfterUse::Late",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 38, RefRole::Type, "Late"),
            "AfterUse::Inner",
            "AfterUse::Inner::Late",
            false,
            &[],
        );

        // Transparent contexts: extern "C", extern "C++", unscoped enum -> supplying scope = Transparent
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 52, RefRole::Type, "CRec"),
            "Transparent",
            "Transparent::CRec",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 53, RefRole::Type, "CppRec"),
            "Transparent",
            "Transparent::CppRec",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 54, RefRole::Expr, "cvar"),
            "Transparent",
            "Transparent::cvar",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 54, RefRole::Expr, "cppvar"),
            "Transparent",
            "Transparent::cppvar",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 54, RefRole::Expr, "CEVal"),
            "Transparent",
            "Transparent::CEnum::CEVal",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 54, RefRole::Expr, "UVal"),
            "Transparent",
            "Transparent::Unscoped::UVal",
            false,
            &[],
        );

        // Inline namespaces (1 level, 2 levels, reopened) record QualStep::Inline hops
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 66, RefRole::Type, "InlOne"),
            "Inl",
            "Inl::InlOne",
            false,
            &["inline:Inl::v1"],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 67, RefRole::Nns, "InlOne"),
            "Inl",
            "Inl::InlOne",
            false,
            &["inline:Inl::v1"],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 68, RefRole::Type, "InlTwo"),
            "Inl",
            "Inl::InlTwo",
            false,
            &["inline:Inl::v1", "inline:Inl::v2"],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 69, RefRole::Nns, "InlTwo"),
            "Inl",
            "Inl::InlTwo",
            false,
            &["inline:Inl::v1", "inline:Inl::v2"],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 70, RefRole::Type, "InlReopen"),
            "Inl",
            "Inl::InlReopen",
            false,
            &["inline:Inl::v1"],
        );

        // Anonymous namespace records implicit using-directive hop (never hidden!)
        for rid in [
            find_row(ast, sm, 77, RefRole::Type, "AnonS"),
            find_row(ast, sm, 78, RefRole::Nns, "AnonS"),
            find_row(ast, sm, 78, RefRole::Expr, "anon_v"),
        ] {
            assert_eq!(refs.route_state(rid), RouteState::Complete);
            let [rt] = refs.routes(rid) else { panic!("expected 1 route") };
            let RouteKind::Ordinary { scope, udir: Some(UdirPath::One(_)), .. } = rt.kind else {
                panic!(
                    "anonymous namespace route must record implicit udir hop, got {:?}",
                    rt.kind
                );
            };
            assert_eq!(scope_name(ast, scope), "AnonHost");
            assert!(
                refs.qual_steps(rt).iter().any(|s| matches!(s, QualStep::Udir(_))),
                "anonymous namespace must keep udir step"
            );
        }

        // Redeclarations: route.found names the latest visible declaration at the point of use
        let p1_rt = refs.routes(find_row(ast, sm, 82, RefRole::Type, "Fwd"))[0];
        let p2_rt = refs.routes(find_row(ast, sm, 84, RefRole::Type, "Fwd"))[0];
        assert_eq!(line_col(sm, ast.decls.get(p1_rt.found).loc()).0, 81);
        assert_eq!(line_col(sm, ast.decls.get(p2_rt.found).loc()).0, 83);
        let ev1_rt = refs.routes(find_row(ast, sm, 89, RefRole::Expr, "ev"))[0];
        let ev2_rt = refs.routes(find_row(ast, sm, 91, RefRole::Expr, "ev"))[0];
        assert_eq!(line_col(sm, ast.decls.get(ev1_rt.found).loc()).0, 88);
        assert_eq!(line_col(sm, ast.decls.get(ev2_rt.found).loc()).0, 90);
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 87, RefRole::Type, "Td"),
            "Redecl",
            "Redecl::Td",
            false,
            &[],
        );

        // Template parameter hiding namespace member stays NotInScope
        for rid in find_rows(ast, sm, 95, RefRole::Type, "T") {
            assert_eq!(refs.route_state(rid), RouteState::NotInScope);
        }

        // Typedef hiding outer tag
        let td_row = find_row(ast, sm, 101, RefRole::Type, "Tag");
        assert_eq!(ast.decls.get(refs.get(td_row).entity.unwrap()).kind(), DeclKind::Typedef);
        assert_single_ord_route(
            ast,
            td_row,
            "TypedefHide::Inner",
            "TypedefHide::Inner::Tag",
            false,
            &[],
        );

        // Implicit/predeclared entities: verified routes (never guessed)
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 104, RefRole::Type, "__builtin_va_list"),
            "::",
            "__builtin_va_list",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_rows(ast, sm, 108, RefRole::Type, "align_val_t")[0],
            "std",
            "std::align_val_t",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_row(ast, sm, 109, RefRole::Type, "type_info"),
            "std",
            "std::type_info",
            false,
            &[],
        );
    });
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins Group 2 vars/bindings/var-templates/enumerators and all NotInScope exclusions"
)]
fn group2_vars_bindings_var_templates_and_all_not_in_scope_exclusions() {
    let src = "\
namespace G2 {
  int gvar = 10;
  struct Pair { int a; int b; };
  Pair gpair{1, 2};
  auto [sb_a, sb_b] = gpair;
  template<class T> constexpr int vt = 1;
  template<class T> constexpr int vt<T*> = 2;
  enum E { EV = 3 };
  enum class SE { SEV = 4 };
  using enum SE;

  int from_def_arg(int x = gvar) { return x; }
  struct WithDmi {
    int m = gvar;
    static int sdm;
    enum ClsEnum { CEV = 5 };
    int mem_fn() { return sdm + CEV + gvar; }
  };
  int from_lambda() {
    auto lam = [cap = gvar](int param) {
      int loc = cap + param + gvar;
      return loc;
    };
    return lam(1);
  }
  template<class T> concept HasReq = requires { gvar; vt<T>; vt<T*>; };
  static_assert(HasReq<int>);
  int use_all() {
    extern int gvar;
    int blk_ext_read = gvar;
    return sb_a + sb_b + vt<int> + vt<int*> + EV + static_cast<int>(SEV) + blk_ext_read;
  }

  // Exclusions that must stay NotInScope:
  struct Tag {};
  union UTag { int x; };
  struct Tag;
  struct Tag *elab_p = nullptr;
  class Tag *elab_c = nullptr;
  union UTag *elab_u = nullptr;
  enum E elab_e = EV;
  struct FriendHost { friend struct Tag; };
  template<class T> struct SpecTmpl {};
  template<> struct SpecTmpl<int> {};
  template struct SpecTmpl<long>;
  void local_types() {
    struct LocalT {};
    typedef int LocalTd;
    LocalT lt;
    LocalTd ltd = 0;
    (void)lt; (void)ltd;
  }
}
";
    for keys in [false, true] {
        parse_unit("wp5497_group2_and_exclusions", src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // Group 2 positives: default arg, DMI, member fn, lambda body, requires-expr,
            // structured binding, var template primary & partial spec, unscoped enumerator.
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 12, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 14, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 17, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 20, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 21, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 26, RefRole::Expr, "gvar"),
                "G2",
                "G2::gvar",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 31, RefRole::Expr, "sb_a"),
                "G2",
                "G2::sb_a",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 31, RefRole::Expr, "sb_b"),
                "G2",
                "G2::sb_b",
                false,
                &[],
            );
            let vt_rows = find_rows(ast, sm, 31, RefRole::Expr, "vt");
            assert_eq!(vt_rows.len(), 2, "expected vt<int> and vt<int*> rows");
            for rid in vt_rows {
                assert_single_ord_route(ast, rid, "G2", "G2::vt", false, &[]);
            }
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 31, RefRole::Expr, "EV"),
                "G2",
                "G2::E::EV",
                false,
                &[],
            );

            // The shadow of `using enum SE;` in the namespace, as for `using SE::SEV;` (WP-5587).
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 31, RefRole::Expr, "SEV"),
                "G2",
                "G2::SEV",
                false,
                &[],
            );

            // Group 2 negatives (must stay NotInScope):
            // static data member, class-member unscoped enumerator, lambda init-capture, param, local,
            // block-scope `extern int gvar;`.
            assert_eq!(
                refs.route_state(find_row(ast, sm, 17, RefRole::Expr, "sdm")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 17, RefRole::Expr, "CEV")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 21, RefRole::Expr, "cap")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 21, RefRole::Expr, "param")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 22, RefRole::Expr, "loc")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 30, RefRole::Expr, "gvar")),
                RouteState::NotInScope
            );

            // Elaborated-type-specifiers referring to an existing tag (`struct Tag *p;`, role Type)
            // MUST stay NotInScope!
            for (line, sp) in [(38, "Tag"), (39, "Tag"), (40, "UTag"), (41, "E")] {
                let rid = find_row(ast, sm, line, RefRole::Type, sp);
                assert_eq!(
                    refs.route_state(rid),
                    RouteState::NotInScope,
                    "elaborated-tag Type row at line {line} ({sp}) must stay NotInScope"
                );
            }

            // Declarator-ids (`Elaborated`, `SpecTarget`) MUST stay NotInScope!
            assert_eq!(
                refs.route_state(find_row(ast, sm, 37, RefRole::Elaborated, "Tag")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 42, RefRole::Elaborated, "Tag")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 44, RefRole::SpecTarget, "SpecTmpl")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 45, RefRole::SpecTarget, "SpecTmpl")),
                RouteState::NotInScope
            );

            // Block-local types stay NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 49, RefRole::Type, "LocalT")),
                RouteState::NotInScope
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 50, RefRole::Type, "LocalTd")),
                RouteState::NotInScope
            );
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins template definition-time routes plus real PCH snapshot and C++20 BMI module round-trips"
)]
fn template_definition_time_routes_and_pch_bmi_roundtrip() {
    let shared = "\
namespace legacy {
  struct AttributeSet { static int get() { return 7; } };
  int gval = 3;
}
namespace helper {
  using legacy::AttributeSet;
  template<class T> int tmpl_use(T x) {
    AttributeSet a;
    (void)a;
    return AttributeSet::get() + legacy::gval + static_cast<int>(x);
  }
  inline int direct_use() { return tmpl_use(1) + tmpl_use(2L); }
}
namespace plain_ns {
  struct PType { static int k() { return 5; } };
  int pvar = 11;
  inline int pfn() {
    PType t;
    (void)t;
    return PType::k() + pvar;
  }
}
";
    // 1. Template definition-time route: pattern gets ONE route, instantiations add no duplicate
    //    pattern entry, dependent names stay NotInScope.
    let tmpl_src = format!(
        "{shared}\
         template<class T> typename T::Inner dep_fn(T);\n\
         int run_all() {{ return helper::direct_use() + plain_ns::pfn(); }}\n"
    );
    for keys in [false, true] {
        parse_unit("wp5497_templates", &tmpl_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;
            let t_row = find_row(ast, sm, 8, RefRole::Type, "AttributeSet");
            let n_row = find_row(ast, sm, 10, RefRole::Nns, "AttributeSet");
            assert_single_ord_route(ast, t_row, "helper", "helper::AttributeSet", false, &[]);
            assert_single_ord_route(ast, n_row, "helper", "helper::AttributeSet", false, &[]);
            assert_eq!(refs.specs_of(t_row).count(), 0);
            assert_eq!(refs.specs_of(n_row).count(), 0);
            // Dependent `T::Inner` stays NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 23, RefRole::Type, "Inner")),
                RouteState::NotInScope
            );
        });
    }

    // 2. Real PCH snapshot build + native continue_preprocessed restore (keys OFF & ON).
    let pdir = scratch("wp5497_pch");
    std::fs::write(pdir.join("h.h"), format!("#pragma once\n{shared}")).unwrap();
    let main_src = "int u() { return helper::direct_use() + plain_ns::pfn(); }\n";
    std::fs::write(pdir.join("use.cpp"), main_src).unwrap();
    for keys in [false, true] {
        let pch = pdir.join(if keys { "h_keys.pch" } else { "h.pch" });
        let pch_path = pch.to_str().unwrap();
        let mut args = vec![
            "-std=c++20",
            TARGET_AARCH64,
            "-fkiln-written-refs",
            "-fkiln-pch-snapshot",
            "-x",
            "c++-header",
            "h.h",
            "-o",
            pch_path,
        ];
        if keys {
            args.push("-fkiln-written-ref-keys");
        }
        run_kiln(&pdir, &args);

        let pch_bytes = std::fs::read(&pch).unwrap();
        let lay = kiln_driver::pch_fuzz::layout(&pch_bytes).expect("pch layout");
        let section = &pch_bytes[lay.snapshot().expect("snapshot section")];
        let roots_start =
            kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
        let mut reader = kiln_snap::Reader::new(&section[roots_start..]);
        let sm: SourceManager = reader.get().expect("SourceManager");
        let interner: std::sync::Arc<kiln_source::symbol::Interner> =
            reader.get().expect("Interner");
        let mut engine = kiln_diag::DiagEngine::new(
            &sm,
            &kiln_diag::DiagOptions::default(),
            kiln_diag::MemorySink::new(),
        );
        engine.snap_restore(&mut reader).expect("DiagEngine");
        let mut pp = kiln_pp::Preprocessor::new(
            &sm,
            &engine,
            &interner,
            kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
        );
        pp.snap_restore(&mut reader).expect("Preprocessor");
        let popts = kiln_parse::ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            written_ref_keys: keys,
            ..kiln_parse::ParseOptions::default()
        };
        let target =
            kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
        let mut sema = kiln_parse::new_sema(
            std::sync::Arc::clone(&interner),
            &engine,
            target.clone(),
            &popts,
            kiln_parse::ConstexprLimits::default(),
        );
        sema.snap_restore(&mut reader).expect("Sema");
        let main_id = sm
            .add_virtual(pdir.join("use.cpp").to_str().unwrap(), main_src.to_owned())
            .expect("main file");
        pp.enter_next_main_file(main_id).expect("enter main file");
        let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
        assert_eq!(engine.error_count(), 0, "PCH restore errors [keys={keys}]");
        let ast = &tu.ast;
        // Locate restored header rows by role + entity name (snapshot sm omits disk text lazily).
        let find_by_entity = |role: RefRole, name: &str| -> WrittenRefId {
            let hits: Vec<WrittenRefId> = ast
                .written_refs
                .iter()
                .filter(|(_, r)| {
                    r.role == role
                        && r.qualifier.link() == kiln_ast::written_refs::QualLink::None
                        && r.entity.is_some_and(|e| decl_name(ast, e) == name)
                })
                .map(|(id, _)| id)
                .collect();
            assert_eq!(hits.len(), 1, "PCH restored {role:?} {name}: got {hits:?}");
            hits[0]
        };
        assert_single_ord_route(
            ast,
            find_by_entity(RefRole::Nns, "legacy::AttributeSet"),
            "helper",
            "helper::AttributeSet",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_by_entity(RefRole::Type, "plain_ns::PType"),
            "plain_ns",
            "plain_ns::PType",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_by_entity(RefRole::Nns, "plain_ns::PType"),
            "plain_ns",
            "plain_ns::PType",
            false,
            &[],
        );
        assert_single_ord_route(
            ast,
            find_by_entity(RefRole::Expr, "plain_ns::pvar"),
            "plain_ns",
            "plain_ns::pvar",
            false,
            &[],
        );
    }

    // 3. C++20 BMI module-image round-trip (keys OFF & ON).
    let mdir = scratch("wp5497_bmi");
    let mod_src = "\
export module wp5497_m;
export namespace legacy {
  struct AttributeSet { static int get() { return 7; } };
  int gval = 3;
}
export namespace helper {
  using legacy::AttributeSet;
}
";
    let use_src = "\
import wp5497_m;
namespace helper {
  AttributeSet t;
  int v = AttributeSet::get();
}
namespace legacy {
  AttributeSet t2;
  int v2 = AttributeSet::get() + gval;
}
";
    std::fs::write(mdir.join("m.cppm"), mod_src).unwrap();
    std::fs::write(mdir.join("use.cpp"), use_src).unwrap();
    let pcm = mdir.join("wp5497_m.pcm");
    let pcm_str = pcm.to_str().unwrap();
    run_kiln(
        &mdir,
        &[
            "-std=c++20",
            TARGET_AARCH64,
            "-fkiln-bmi-image",
            "--precompile",
            "-x",
            "c++-module",
            "m.cppm",
            "-o",
            pcm_str,
        ],
    );
    let mod_file = format!("-fmodule-file=wp5497_m={pcm_str}");
    for keys in [false, true] {
        let args = [
            "-std=c++20".to_owned(),
            TARGET_AARCH64.to_owned(),
            "-fsyntax-only".to_owned(),
            "-fkiln-bmi-image".to_owned(),
            mod_file.clone(),
            mdir.join("use.cpp").to_str().unwrap().to_owned(),
        ];
        let mut opts = FrontEndOptions::default();
        opts.written_refs = true;
        opts.written_ref_keys = keys;
        let r = run_front_end("kiln++", &args, opts, |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 3, RefRole::Type, "AttributeSet"),
                "helper",
                "helper::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 4, RefRole::Nns, "AttributeSet"),
                "helper",
                "helper::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 7, RefRole::Type, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 8, RefRole::Nns, "AttributeSet"),
                "legacy",
                "legacy::AttributeSet",
                false,
                &[],
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 8, RefRole::Expr, "gval"),
                "legacy",
                "legacy::gval",
                false,
                &[],
            );
        })
        .unwrap();
        assert_eq!(r.errors, 0, "BMI consumer[keys={keys}]: {:?}", r.first_error);
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins invariant P sabotage across every covered role and RequalSession route usage"
)]
fn invariant_p_catches_sabotaged_covered_roles_and_requal_uses_routes() {
    // 1. Invariant P sabotage pin on every covered role (Type, Nns, Template, Base, Concept, MemInit, Expr var/enum).
    let src = "\
namespace P {
  struct Base { Base(int) {} };
  using Alias = Base;
  struct S { static int get(); };
  template<class T> struct Box {};
  template<class T> concept C = __is_same(T, int);
  int gvar = 1;
  enum E { EV = 2 };

  S t;
  int n = S::get();
  Box<int> b;
  struct D : Alias { D() : Alias(1) {} };
  static_assert(C<int>);
  int e = gvar + EV;
  struct S *elab_ok = nullptr;
}
";
    let sm = SourceManager::new();
    let fid = sm.add_virtual("sabotage.cpp", src.to_owned()).expect("file");
    let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
    let sink = kiln_diag::MemorySink::new();
    let engine = kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink.clone());
    let target =
        kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
    let popts = kiln_parse::ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        ..kiln_parse::ParseOptions::default()
    };
    let mut pp = kiln_pp::Preprocessor::new(
        &sm,
        &engine,
        &interner,
        kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
    );
    pp.enter_main_file(fid);
    let (mut sema, _) = kiln_parse::parse_preprocessed_retained(
        pp,
        std::sync::Arc::clone(&interner),
        &engine,
        target,
        &popts,
        kiln_parse::ConstexprLimits::default(),
        None,
    );
    assert_eq!(engine.error_count(), 0);
    // Clean run: 0 invariant P faults (including elaborated-tag `struct S *elab_ok` staying NotInScope).
    sema.report_written_ref_faults();
    let clean_faults: Vec<_> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
        .collect();
    assert!(clean_faults.is_empty(), "unexpected clean faults: {clean_faults:?}");

    // Sabotage each covered role and confirm invariant P catches EVERY ONE.
    let targets = [
        (10, RefRole::Type, "S"),
        (11, RefRole::Nns, "S"),
        (12, RefRole::Template, "Box"),
        (13, RefRole::Base, "Alias"),
        (13, RefRole::MemInit, "Alias"),
        (14, RefRole::Concept, "C"),
        (15, RefRole::Expr, "gvar"),
        (15, RefRole::Expr, "EV"),
    ];
    for (line, role, sp) in targets {
        let id = find_row(&sema.ast, &sm, line, role, sp);
        assert_eq!(sema.ast.written_refs.route_state(id), RouteState::Complete);
        sema.ast.written_refs.clear_routes(id);
    }
    sema.report_written_ref_faults();
    let faults: Vec<String> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
        .map(|d| d.message)
        .collect();
    assert_eq!(
        faults.len(),
        targets.len(),
        "expected invariant P fault for every sabotaged role, got: {faults:?}"
    );
    for (_, _, sp) in targets {
        assert!(
            faults.iter().any(|m| m.contains(&format!("{sp:?}")) && m.contains("invariant P")),
            "missing invariant P fault for {sp}: {faults:?}"
        );
    }

    // 2. RequalSession check on Shape A & Shape B: both rows now have Complete routes
    //    (exercising the RouteState::Complete path in requal rather than the NotInScope fallback).
    let requal_src = "\
namespace legacy { struct AttributeSet { static int get(); }; }
namespace legacy { AttributeSet a; int v = AttributeSet::get(); }
namespace helper { using legacy::AttributeSet; AttributeSet b; int w = AttributeSet::get(); }
";
    let dir = scratch("wp5497_requal");
    let main = dir.join("t.cpp");
    std::fs::write(&main, requal_src).unwrap();
    let args = [
        "-std=c++20".to_owned(),
        TARGET_AARCH64.to_owned(),
        "-fsyntax-only".to_owned(),
        main.to_str().unwrap().to_owned(),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.pp_record = true;
    let r = run_front_end("kiln++", &args, opts, |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let session = RequalSession::new(ast, sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let legacy_ns = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Namespace && decl_name(ast, d) == "legacy"
            })
            .expect("legacy ns");
        let helper_ns = ast
            .decls
            .ids()
            .find(|&d| {
                ast.decls.get(d).kind() == DeclKind::Namespace && decl_name(ast, d) == "helper"
            })
            .expect("helper ns");
        let a_nns = find_row(ast, sm, 2, RefRole::Nns, "AttributeSet");
        let b_nns = find_row(ast, sm, 3, RefRole::Nns, "AttributeSet");
        assert_eq!(ast.written_refs.route_state(a_nns), RouteState::Complete);
        assert_eq!(ast.written_refs.route_state(b_nns), RouteState::Complete);
        assert_eq!(session.projected_ref_owner(a_nns).unwrap(), NsRef::Real(legacy_ns));
        assert_eq!(session.projected_ref_owner(b_nns).unwrap(), NsRef::Real(legacy_ns));
        let _ = helper_ns;
    })
    .unwrap();
    assert_eq!(r.errors, 0, "{:?}", r.first_error);
}

#[test]
fn concept_using_shadows_and_partial_spec_friend_injected_name() {
    let src = "\
namespace detail {
  template<class T> concept IsInt = __is_same(T, int);
}
namespace pubns {
  using detail::IsInt;
  template<IsInt T> int constrained_fn(T x) { return x; }
  static_assert(IsInt<int>);
  int blk_use() {
    using detail::IsInt;
    if constexpr (IsInt<int>) { return 1; }
    return 0;
  }
}
namespace ex {
  template<class T, class E> struct Expected {};
  template<class E> struct Expected<void, E> {
    template<class U, class E2>
    friend constexpr bool operator==(const Expected& a, const Expected<U, E2>& b) {
      (void)a; (void)b;
      return true;
    }
  };
}
";
    let sm = SourceManager::new();
    let fid = sm.add_virtual("concept_shadow_and_friend.cpp", src.to_owned()).expect("file");
    let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
    let sink = kiln_diag::MemorySink::new();
    let engine = kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink.clone());
    let target =
        kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
    let popts = kiln_parse::ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        ..kiln_parse::ParseOptions::default()
    };
    let mut pp = kiln_pp::Preprocessor::new(
        &sm,
        &engine,
        &interner,
        kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
    );
    pp.enter_main_file(fid);
    let (sema, _) = kiln_parse::parse_preprocessed_retained(
        pp,
        std::sync::Arc::clone(&interner),
        &engine,
        target,
        &popts,
        kiln_parse::ConstexprLimits::default(),
        None,
    );
    assert_eq!(engine.error_count(), 0);
    sema.report_written_ref_faults();
    let faults: Vec<_> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
        .collect();
    assert!(faults.is_empty(), "unexpected invariant P faults: {faults:?}");

    let ast = &sema.ast;
    let refs = &ast.written_refs;

    // Namespace-scope `using detail::IsInt;`: both type-constraint (line 6) and concept-id (line 7)
    // retain `found = pubns::IsInt` (`UsingShadow`) and record `ord(pubns->pubns::IsInt)`.
    for line in [6, 7] {
        let rid = find_row(ast, &sm, line, RefRole::Concept, "IsInt");
        let found = refs.get(rid).found.expect("namespace concept UsingShadow");
        assert_eq!(ast.decls.get(found).kind(), DeclKind::UsingShadow);
        assert_eq!(decl_name(ast, found), "pubns::IsInt");
        assert_single_ord_route(ast, rid, "pubns", "pubns::IsInt", false, &[]);
        match using_declaration_routes(ast, &sm, rid, None) {
            UsingDeclarationRoutes::Selected { binding, .. } => {
                assert_eq!(binding.chain.len(), 1);
                assert_eq!(decl_name(ast, binding.entity), "detail::IsInt");
            }
            other => panic!("expected Selected for line {line}, got {other:?}"),
        }
    }

    // Block-scope `using detail::IsInt;` (line 10): retains block-scope `UsingShadow` in `found`
    // and gets its verified block-scope using-shadow ordinary route (matching block-scope `using`
    // of types/variables).
    let blk_concept = find_row(ast, &sm, 10, RefRole::Concept, "IsInt");
    let blk_found = refs.get(blk_concept).found.expect("block concept UsingShadow");
    assert_eq!(ast.decls.get(blk_found).kind(), DeclKind::UsingShadow);
    assert_single_ord_route(ast, blk_concept, "pubns::blk_use", "IsInt", false, &[]);
    assert!(
        matches!(
            using_declaration_routes(ast, &sm, blk_concept, None),
            UsingDeclarationRoutes::Unknown(_)
        ),
        "block-scope using-declaration has no namespace-level declaration key"
    );

    // Friend inside class template partial specialization `Expected<void, E>` naming
    // `Expected<U, E2>` (line 18): resolves to the partial spec's injected-class-name in class
    // scope and stays `NotInScope` with zero invariant P faults.
    let friend_tmpl = find_row(ast, &sm, 18, RefRole::Template, "Expected");
    assert_eq!(refs.route_state(friend_tmpl), RouteState::NotInScope);
}

/// Ten included-file scope-walk shapes reduced from real code (WP-5497):
/// pins `route_state`, `route_flags`, route kind/scope/found/selected across
/// enclosing namespace, nested namespace, file/block using-directives, inline
/// namespace through directive, and block-local/param/tparam/local-class hiding.
#[test]
#[allow(clippy::too_many_lines)]
fn included_file_ten_scope_shapes() {
    let cases: &[(&str, &str, &str, &str, RefRole, &str)] = &[
        (
            "1_plain_type_inside_old_ns",
            "namespace legacy {",
            "AttributeSet v;",
            "}",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "2_qualifier_inside_old_ns",
            "namespace legacy {",
            "int x=AttributeSet::get();",
            "}",
            RefRole::Nns,
            "AttributeSet",
        ),
        (
            "3_plain_type_file_directive",
            "using namespace legacy;",
            "AttributeSet v;",
            "",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "4_block_directive",
            "void f(){ using namespace legacy;",
            "AttributeSet v;",
            "}",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "5_local_var_in_old_ns_fn",
            "namespace legacy { inline int f(){ int AttributeSet=0;",
            "int y=AttributeSet;",
            "return y; } }",
            RefRole::Expr,
            "AttributeSet",
        ),
        (
            "6_param_in_old_ns_fn",
            "namespace legacy { inline int f(int AttributeSet){",
            "int y=AttributeSet;",
            "return y; } }",
            RefRole::Expr,
            "AttributeSet",
        ),
        (
            "7_tparam_in_old_ns",
            "namespace legacy { template<class AttributeSet> int f(){",
            "AttributeSet v{};",
            "return 0; } }",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "8_local_class_in_old_ns_fn",
            "namespace legacy { inline int f(){ struct AttributeSet {};",
            "AttributeSet v;",
            "return 0; } }",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "9_nested_ns_inside_old",
            "namespace legacy { namespace inner {",
            "AttributeSet v;",
            "} }",
            RefRole::Type,
            "AttributeSet",
        ),
        (
            "10_inline_ns_member",
            "namespace legacy { inline namespace v1 { struct Other {}; } } using namespace legacy;",
            "Other v;",
            "",
            RefRole::Type,
            "Other",
        ),
    ];

    for &(name, prefix, inc_line, suffix, role, spelling) in cases {
        let main_src = format!(
            "namespace legacy {{ struct AttributeSet {{ static int get(); }}; }}\n\
             {prefix}\n\
             #include \"gen.inc\"\n\
             {suffix}\n"
        );
        let inc_content = format!("{inc_line}\n");
        parse_unit(
            &format!("ten_shapes_{name}"),
            &main_src,
            "-std=c++20",
            false,
            &[("gen.inc", inc_content.as_str())],
            |fe| {
                let (ast, sm) = (fe.ast, fe.sm);
                let refs = &ast.written_refs;
                let matches: Vec<WrittenRefId> = ast
                    .written_refs
                    .iter()
                    .filter(|(_, r)| {
                        let Some(lc) = sm.line_col(sm.spelling_loc(r.range.lo)) else {
                            return false;
                        };
                        sm.file_name(lc.file).ends_with("gen.inc")
                            && r.role == role
                            && sm.span_text(r.range) == Some(spelling)
                    })
                    .map(|(id, _)| id)
                    .collect();
                assert_eq!(matches.len(), 1, "{name}: expected 1 row in gen.inc");
                let id = matches[0];
                let state = refs.route_state(id);
                let flags = refs.route_flags(id);
                match name {
                    "1_plain_type_inside_old_ns"
                    | "2_qualifier_inside_old_ns"
                    | "9_nested_ns_inside_old" => {
                        assert_single_ord_route(
                            ast,
                            id,
                            "legacy",
                            "legacy::AttributeSet",
                            false,
                            &[],
                        );
                    }
                    "3_plain_type_file_directive" | "4_block_directive" => {
                        assert_single_ord_route(
                            ast,
                            id,
                            "::",
                            "legacy::AttributeSet",
                            true,
                            &["udir:legacy"],
                        );
                    }
                    "5_local_var_in_old_ns_fn"
                    | "6_param_in_old_ns_fn"
                    | "7_tparam_in_old_ns"
                    | "8_local_class_in_old_ns_fn" => {
                        assert_eq!(state, RouteState::NotInScope, "{name}");
                        assert_eq!(flags, 0, "{name}");
                        assert!(refs.routes(id).is_empty(), "{name}");
                    }
                    "10_inline_ns_member" => {
                        assert_single_ord_route(
                            ast,
                            id,
                            "::",
                            "legacy::Other",
                            true,
                            &["udir:legacy", "inline:legacy::v1"],
                        );
                    }
                    _ => unreachable!(),
                }
            },
        );
    }
}

/// Rows whose target did NOT come from a plain namespace scope walk —
/// specifically (1) a specialization injected-class-name inside an explicit
/// instantiation's parameter list (both valid and errored) and (2) a
/// typo-corrected template name (`struct v<int> *p;` -> `a::v`) — stay
/// `NotInScope` with zero invariant P faults (WP-5497).
#[test]
fn non_plain_walk_errored_explicit_inst_and_typo_template_stay_not_in_scope() {
    let check_error_tu = |name: &str, src: &str, expect_errors: bool, line: u32, sp: &str| {
        let sm = SourceManager::new();
        let fid = sm.add_virtual(name, src.to_owned()).expect("file");
        let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
        let sink = kiln_diag::MemorySink::new();
        let engine =
            kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink.clone());
        let target =
            kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
        let popts = kiln_parse::ParseOptions {
            std: kiln_lex::Std::Cxx20,
            written_refs: true,
            ..kiln_parse::ParseOptions::default()
        };
        let mut pp = kiln_pp::Preprocessor::new(
            &sm,
            &engine,
            &interner,
            kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
        );
        pp.enter_main_file(fid);
        let (sema, _) = kiln_parse::parse_preprocessed_retained(
            pp,
            std::sync::Arc::clone(&interner),
            &engine,
            target,
            &popts,
            kiln_parse::ConstexprLimits::default(),
            None,
        );
        if expect_errors {
            assert!(engine.error_count() > 0, "{name}: expected parse/sema errors");
        } else {
            assert_eq!(engine.error_count(), 0, "{name}: expected 0 errors");
        }
        let _ = sink.take();
        sema.report_written_ref_faults();
        let faults: Vec<_> = sink
            .take()
            .into_iter()
            .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
            .collect();
        assert!(faults.is_empty(), "{name}: unexpected invariant P faults: {faults:?}");

        let rows = find_rows(&sema.ast, &sm, line, RefRole::Template, sp);
        assert!(!rows.is_empty(), "{name}: missing Template row {sp} at line {line}");
        let param_row = *rows.last().unwrap();
        assert_eq!(
            sema.ast.written_refs.route_state(param_row),
            RouteState::NotInScope,
            "{name}: non-plain-walk row {sp} at line {line} must stay NotInScope"
        );
    };

    // 1a. Errored explicit instantiation of implicitly-declared operator=:
    //     parameter `const ImpC<int>&` is parsed in ImpC<int>'s class scope,
    //     while its ParmVar stays at TU scope after the explicit-inst error.
    let err_expl = "\
template<class T> struct ImpC {
  template<class U> ImpC& operator=(const U&) { return *this; }
};
template ImpC<int>& ImpC<int>::operator=(const ImpC<int>&);
";
    check_error_tu("err_expl_inst.cpp", err_expl, true, 4, "ImpC");

    // 1b. Valid explicit instantiation of a member function taking `const ImpC<int>&`.
    let ok_expl = "\
template<class T> struct ImpC {
  void f(const ImpC&);
};
template<class T> void ImpC<T>::f(const ImpC<T>&) {}
template void ImpC<int>::f(const ImpC<int>&);
";
    check_error_tu("ok_expl_inst.cpp", ok_expl, false, 5, "ImpC");

    // 2. Typo-corrected template name (`struct v<int> *p;` in namespace c -> `a::v`):
    //    no scope walk found `a::v`, so no route may be invented and invariant P stays quiet.
    let typo_src = "\
namespace a { template<class T> struct v {}; }
namespace c {
struct v<int> *p;
}
";
    check_error_tu("typo_template.cpp", typo_src, true, 3, "v");
}

/// Reduced from real code: an included file containing both a file-scope
/// function (using a file-level `using namespace llvm;`) and an out-of-line
/// qualified function definition `AttributeList Intrinsic::getAttributes(...)`.
/// Pre-declarator-id rows keep `udir=llvm@3:1`, while post-declarator-id
/// parameter and body rows (looked up from inside `llvm::Intrinsic`) carry
/// `Complete` plain scope-walk routes (`ord(llvm->...)` / `ord(llvm::Intrinsic->...)`).
#[test]
#[allow(clippy::too_many_lines)]
fn included_file_qualified_declarator_suffix_routes() {
    let main_src = "\
namespace llvm { struct LLVMContext {}; struct AttributeSet {}; struct AttributeList {};
namespace Intrinsic { typedef unsigned ID; AttributeList getAttributes(LLVMContext &C, ID id); } }
using namespace llvm;
#include \"gen.inc\"
";
    let gen_inc = "\
static AttributeSet f(LLVMContext &C, unsigned ID) { return AttributeSet(); }
AttributeList Intrinsic::getAttributes(LLVMContext &C, ID id) { AttributeSet s; return AttributeList(); }
";
    for keys in [false, true] {
        parse_unit(
            "wp5497_shape11_qual_suffix",
            main_src,
            "-std=c++20",
            keys,
            &[("gen.inc", gen_inc)],
            |fe| {
                let (ast, sm) = (fe.ast, fe.sm);
                let find_inc = |line: u32, col: u32, role: RefRole, sp: &str| -> WrittenRefId {
                    let hits: Vec<WrittenRefId> = ast
                        .written_refs
                        .iter()
                        .filter(|(_, r)| {
                            let Some(lc) = sm.line_col(sm.spelling_loc(r.range.lo)) else {
                                return false;
                            };
                            sm.file_name(lc.file).ends_with("gen.inc")
                                && lc.line == line
                                && lc.col == col
                                && r.role == role
                                && sm.span_text(r.range) == Some(sp)
                        })
                        .map(|(id, _)| id)
                        .collect();
                    assert_eq!(
                        hits.len(),
                        1,
                        "expected 1 gen.inc row at {line}:{col} {role:?} '{sp}', got {hits:?}"
                    );
                    hits[0]
                };

                // Pre-declarator-id rows keep file-scope using-directive routes.
                assert_single_ord_route(
                    ast,
                    find_inc(1, 8, RefRole::Type, "AttributeSet"),
                    "::",
                    "llvm::AttributeSet",
                    true,
                    &["udir:llvm"],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(1, 23, RefRole::Type, "LLVMContext"),
                    "::",
                    "llvm::LLVMContext",
                    true,
                    &["udir:llvm"],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(1, 61, RefRole::Type, "AttributeSet"),
                    "::",
                    "llvm::AttributeSet",
                    true,
                    &["udir:llvm"],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(2, 1, RefRole::Type, "AttributeList"),
                    "::",
                    "llvm::AttributeList",
                    true,
                    &["udir:llvm"],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(2, 15, RefRole::Nns, "Intrinsic"),
                    "::",
                    "llvm::Intrinsic",
                    true,
                    &["udir:llvm"],
                );

                // Post-declarator-id parameter and body rows (inside llvm::Intrinsic):
                // Complete plain scope-walk routes naming the supplying enclosing namespace.
                assert_single_ord_route(
                    ast,
                    find_inc(2, 40, RefRole::Type, "LLVMContext"),
                    "llvm",
                    "llvm::LLVMContext",
                    false,
                    &[],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(2, 56, RefRole::Type, "ID"),
                    "llvm::Intrinsic",
                    "llvm::Intrinsic::ID",
                    false,
                    &[],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(2, 65, RefRole::Type, "AttributeSet"),
                    "llvm",
                    "llvm::AttributeSet",
                    false,
                    &[],
                );
                assert_single_ord_route(
                    ast,
                    find_inc(2, 88, RefRole::Type, "AttributeList"),
                    "llvm",
                    "llvm::AttributeList",
                    false,
                    &[],
                );
            },
        );
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins dependent member-access qualifiers, destructors, concrete twins, and friend-type Elaborated exclusions"
)]
fn dependent_member_access_qualifiers_and_friend_type_elaborated_stay_not_in_scope() {
    // 1. All six dependent member-access qualifier / destructor spellings stay
    //    `RouteState::NotInScope` (both with keys off and on), while concrete
    //    object controls keep their existing behavior (`d.Base::m()` resolved
    //    in `Der` stays `NotInScope`; `p->::A::Base::m()` rooted keeps qualified route).
    let dep_src = "\
namespace A {
  struct Base { int m() { return 1; } };
  using Alias = Base;
  template<class U> struct TB { int k() { return 3; } };
  struct Der : Base, TB<int> {};

  template<class T> int call_base(T* p) {
    return p->Base::m() + p->Alias::m();
  }
  template<class T> int call_tb(T& r, T* p) {
    return r.TB<int>::k() + p->template TB<int>::k();
  }
  template<class T> void call_dtor_qual(T* p) {
    p->Base::~Base();
  }
  template<class T> void call_dtor_unqual(T* p) {
    p->~Base();
  }

  int concrete_twin(Der& d, Der* p) {
    return d.Base::m() + p->::A::Base::m();
  }
}
struct OB { int m() { return 2; } };
struct Other : OB {
  typedef OB Base;
  typedef OB Alias;
};
int main() {
  Other o;
  A::Der d;
  A::Base b;
  A::call_dtor_unqual(&b);
  A::call_dtor_qual(&d);
  return A::call_base(&d) + A::call_base(&o) + A::call_tb(d, &d) + A::concrete_twin(d, &d);
}
";
    for keys in [false, true] {
        parse_unit("wp5497_dep_member_qual_not_in_scope", dep_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // Line 8: p->Base::m() + p->Alias::m()
            assert_eq!(
                refs.route_state(find_row(ast, sm, 8, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "p->Base::m() must stay NotInScope (keys={keys})"
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 8, RefRole::Nns, "Alias")),
                RouteState::NotInScope,
                "p->Alias::m() must stay NotInScope (keys={keys})"
            );
            // Line 11: r.TB<int>::k() + p->template TB<int>::k()
            let tb_rows = find_rows(ast, sm, 11, RefRole::Nns, "TB");
            assert_eq!(tb_rows.len(), 2, "expected both TB<int> Nns rows on line 11");
            for rid in tb_rows {
                assert_eq!(
                    refs.route_state(rid),
                    RouteState::NotInScope,
                    "TB<int>::k() must stay NotInScope (keys={keys})"
                );
            }
            // Line 14: p->Base::~Base() (both `F` and `~Base` are RefRole::Type)
            let line14_base = find_rows(ast, sm, 14, RefRole::Type, "Base");
            assert_eq!(line14_base.len(), 2, "expected F and ~Base Type rows on line 14");
            for rid in line14_base {
                assert_eq!(
                    refs.route_state(rid),
                    RouteState::NotInScope,
                    "p->Base::~Base() row must stay NotInScope (keys={keys})"
                );
            }
            // Line 17: p->~Base()
            assert_eq!(
                refs.route_state(find_row(ast, sm, 17, RefRole::Type, "Base")),
                RouteState::NotInScope,
                "p->~Base() must stay NotInScope (keys={keys})"
            );

            // Concrete twin line 21: d.Base::m() resolved in Der stays NotInScope;
            // p->::A::Base::m() starts at global scope `::` and keeps its qualified route.
            let line21_base = find_rows(ast, sm, 21, RefRole::Nns, "Base");
            assert_eq!(line21_base.len(), 2);
            assert_eq!(refs.route_state(line21_base[0]), RouteState::NotInScope);
            assert_eq!(refs.route_state(line21_base[1]), RouteState::Complete);
        });
    }

    // 2. Keyword-less friend type declarations (`friend X;`, `friend T<int>;`)
    //    re-roled to `RefRole::Elaborated` stay `RouteState::NotInScope`, while
    //    a friend type reached through a `using namespace`, a `using`-shadow,
    //    or a written qualifier keeps its route (WP-5497, WP-5523).
    let friend_src = "\
namespace A {
  struct X {};
  template<class> struct T {};
  namespace Q { struct Y {}; }
  struct C {
    friend X;
    friend T<int>;
    friend Q::Y;
  };
}
namespace B {
  using namespace A;
  struct D {
    friend X;
  };
}
namespace UD {
  using A::X;
  struct D {
    friend X;
  };
}
";
    for keys in [false, true] {
        parse_unit("wp5497_friend_type_elaborated", friend_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            let fx = find_row(ast, sm, 6, RefRole::Elaborated, "X");
            assert_eq!(
                refs.route_state(fx),
                RouteState::NotInScope,
                "plain friend X; must stay NotInScope (keys={keys})"
            );
            let ft = find_row(ast, sm, 7, RefRole::Elaborated, "T");
            assert_eq!(
                refs.route_state(ft),
                RouteState::NotInScope,
                "plain friend T<int>; must stay NotInScope (keys={keys})"
            );
            // Control: qualified friend Q::Y keeps its qualified route `qual(A::Q->A::Q::Y)`.
            let fqy = find_row(ast, sm, 8, RefRole::Elaborated, "Y");
            assert_eq!(
                refs.route_state(fqy),
                RouteState::Complete,
                "qualified friend Q::Y must keep Complete route (keys={keys})"
            );
            let [fqy_rt] = refs.routes(fqy) else {
                panic!("expected 1 route for friend Q::Y, got {:?}", refs.routes(fqy));
            };
            let RouteKind::Qualified { ns: fqy_scope, .. } = fqy_rt.kind else {
                panic!("expected Qualified route for friend Q::Y, got {:?}", fqy_rt.kind);
            };
            assert_eq!(scope_name(ast, fqy_scope), "A::Q");
            assert_eq!(decl_name(ast, fqy_rt.found), "A::Q::Y");

            // Control: friend X; reached through `using namespace A;` keeps its udir route
            // (nearest common enclosing namespace of `B` and `A` is `::`).
            let udir_fx = find_row(ast, sm, 14, RefRole::Elaborated, "X");
            assert_single_ord_route(ast, udir_fx, "::", "A::X", true, &["udir:A"]);

            // Control: friend X; reached through `using A::X;` keeps its shadow & ordinary route.
            let shadow_fx = find_row(ast, sm, 20, RefRole::Elaborated, "X");
            assert_eq!(
                refs.get(shadow_fx).found.map(|d| decl_name(ast, d)),
                Some("UD::X".to_owned()),
                "using-shadow friend X must keep found=UD::X (keys={keys})"
            );
            assert_single_ord_route(ast, shadow_fx, "UD", "UD::X", false, &[]);
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins namespace-headed dependent member qualifiers, this-> in dependent-base templates, and rooted controls"
)]
fn wp5523_dependent_member_namespace_and_this_qualifiers_stay_not_in_scope() {
    // 1. Namespace / alias / inline-namespace / udir-namespace first component
    //    after `.` / `->` on a type-dependent object (and every component rooted
    //    at it, including destructors) stays `RouteState::NotInScope`, while
    //    `::`-rooted qualifiers and concrete non-dependent objects keep routes.
    let ns_src = "\
namespace OuterUdir {
  namespace UdirNs { struct Base { int m() { return 4; } }; }
}
namespace A {
  namespace In { struct Base { int m() { return 1; } }; }
  namespace Alias = In;
  inline namespace InlNs { struct InlBase { int m() { return 5; } }; }
  using namespace OuterUdir;

  template<class T> int nsq(T* p) { return p->In::Base::m(); }
  template<class T> int nsq_enclosing(T* p) { return p->A::In::Base::m(); }
  template<class T> void nsq_dtor(T* p) { p->In::Base::~Base(); }
  template<class T> int nsq_alias(T* p) { return p->Alias::Base::m(); }
  template<class T> int nsq_inline(T* p) { return p->InlNs::InlBase::m(); }
  template<class T> int nsq_udir(T* p) { return p->UdirNs::Base::m(); }
  template<class T> int nsq_rooted(T* p) { return p->::A::In::Base::m(); }
  template<class T> void nsq_rooted_dtor(T* p) { p->::A::In::Base::~Base(); }

  int concrete_nsq(In::Base* p) { return p->In::Base::m(); }
}
struct OB { int m() { return 2; } };
struct Other : A::In::Base, OB {
  struct In { typedef OB Base; };
};
int main() {
  Other o;
  A::In::Base b;
  A::InlNs::InlBase ib;
  OuterUdir::UdirNs::Base ub;
  A::nsq_dtor(&b);
  A::nsq_rooted_dtor(&b);
  return A::nsq(&o) + A::nsq_enclosing(&b) + A::nsq_alias(&b)
       + A::nsq_inline(&ib) + A::nsq_udir(&ub) + A::nsq_rooted(&o)
       + A::concrete_nsq(&b);
}
";
    for keys in [false, true] {
        parse_unit("wp5523_dep_member_ns_qual", ns_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // Line 10: p->In::Base::m() -> both In and Base stay NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 10, RefRole::Nns, "In")),
                RouteState::NotInScope,
                "p->In::Base::m() `In` must stay NotInScope (keys={keys})"
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 10, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "p->In::Base::m() `Base` must stay NotInScope (keys={keys})"
            );
            // Line 11: p->A::In::Base::m() -> A, In, Base all stay NotInScope
            for name in ["A", "In", "Base"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 11, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "p->A::In::Base::m() `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 12: p->In::Base::~Base() -> In (Nns), Base (Type), ~Base (Type) all NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 12, RefRole::Nns, "In")),
                RouteState::NotInScope,
                "p->In::Base::~Base() `In` must stay NotInScope (keys={keys})"
            );
            let line12_bases = find_rows(ast, sm, 12, RefRole::Type, "Base");
            assert_eq!(line12_bases.len(), 2);
            for rid in line12_bases {
                assert_eq!(
                    refs.route_state(rid),
                    RouteState::NotInScope,
                    "p->In::Base::~Base() `Base` row must stay NotInScope (keys={keys})"
                );
            }
            // Line 13: p->Alias::Base::m()
            for name in ["Alias", "Base"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 13, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "p->Alias::Base::m() `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 14: p->InlNs::InlBase::m()
            for name in ["InlNs", "InlBase"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 14, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "p->InlNs::InlBase::m() `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 15: p->UdirNs::Base::m()
            for name in ["UdirNs", "Base"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 15, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "p->UdirNs::Base::m() `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 16: p->::A::In::Base::m() (`::`-rooted) keeps Complete qual routes on all components
            for name in ["A", "In", "Base"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 16, RefRole::Nns, name)),
                    RouteState::Complete,
                    "p->::A::In::Base::m() `{name}` must keep Complete route (keys={keys})"
                );
            }
            // Line 17: p->::A::In::Base::~Base() (`::`-rooted) keeps Complete routes on A, In, and first Base
            for name in ["A", "In"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 17, RefRole::Nns, name)),
                    RouteState::Complete,
                    "p->::A::In::Base::~Base() `{name}` must keep Complete route (keys={keys})"
                );
            }
            let line17_bases = find_rows(ast, sm, 17, RefRole::Type, "Base");
            assert_eq!(line17_bases.len(), 2);
            assert_eq!(
                refs.route_state(line17_bases[0]),
                RouteState::Complete,
                "p->::A::In::Base::~Base() first `Base` must keep Complete route (keys={keys})"
            );
            // Line 19: concrete non-dependent `p->In::Base::m()` keeps Complete routes
            let line19_in = find_rows(ast, sm, 19, RefRole::Nns, "In");
            assert_eq!(line19_in.len(), 2);
            assert_single_ord_route(ast, line19_in[1], "A", "A::In", false, &[]);
            assert_eq!(
                refs.route_state(find_row(ast, sm, 19, RefRole::Nns, "Base")),
                RouteState::Complete,
                "concrete p->In::Base::m() `Base` must keep Complete route (keys={keys})"
            );
        });
    }

    // 2. `this->Base::m()`, `this->Base::~Base()`, `this->~Base()`,
    //    `(*this).Base::m()`, and `[this]() { return this->Base::m(); }` in a
    //    class template with a dependent base all stay `RouteState::NotInScope`.
    //    Controls: non-dependent base class template (class lookup finds `Base` ->
    //    NotInScope), non-template class (`this->Base::m()` class lookup NotInScope,
    //    `this->In::Base::m()` Complete), and `this->::A::Base::m()` (Complete).
    let this_src = "\
namespace A {
  struct Base { int m() { return 1; } };
  namespace In { struct IBase { int m() { return 2; } }; }

  template<class T> struct DB : T {
    int g_arrow() { return this->Base::m(); }
    int g_dot() { return (*this).Base::m(); }
    int g_lam() { return [this]() { return this->Base::m(); }(); }
    void g_dtor_qual() { this->Base::~Base(); }
    void g_dtor_unqual() { this->~Base(); }
    int g_rooted() { return this->::A::Base::m(); }
  };

  template<class T> struct NDB : Base {
    int g() { return this->Base::m(); }
  };

  struct NonTmpl : Base, In::IBase {
    int g_base() { return this->Base::m(); }
    int g_ns() { return this->In::IBase::m(); }
  };
}
int main() {
  A::DB<A::Base> db;
  A::NDB<int> ndb;
  A::NonTmpl nt;
  db.g_dtor_qual();
  return db.g_arrow() + db.g_dot() + db.g_lam() + db.g_rooted()
       + ndb.g() + nt.g_base() + nt.g_ns();
}
";
    for keys in [false, true] {
        parse_unit("wp5523_this_dep_base", this_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            for (label, line) in [
                ("this->Base::m()", 6),
                ("(*this).Base::m()", 7),
                ("[this]() { this->Base::m(); }", 8),
            ] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, line, RefRole::Nns, "Base")),
                    RouteState::NotInScope,
                    "{label} must stay NotInScope (keys={keys})"
                );
            }
            let line9_bases = find_rows(ast, sm, 9, RefRole::Type, "Base");
            assert_eq!(line9_bases.len(), 2);
            for rid in line9_bases {
                assert_eq!(
                    refs.route_state(rid),
                    RouteState::NotInScope,
                    "this->Base::~Base() must stay NotInScope (keys={keys})"
                );
            }
            assert_eq!(
                refs.route_state(find_row(ast, sm, 10, RefRole::Type, "Base")),
                RouteState::NotInScope,
                "this->~Base() must stay NotInScope (keys={keys})"
            );
            // Line 11: `this->::A::Base::m()` (`::`-rooted) keeps Complete routes
            for name in ["A", "Base"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 11, RefRole::Nns, name)),
                    RouteState::Complete,
                    "this->::A::Base::m() `{name}` must keep Complete route (keys={keys})"
                );
            }
            // Line 15: non-dependent base class template (`NDB : Base`): class lookup finds Base -> NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 15, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "NDB this->Base::m() found in class stays NotInScope (keys={keys})"
            );
            // Line 19: non-template class `this->Base::m()` found in class stays NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 19, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "NonTmpl this->Base::m() stays NotInScope (keys={keys})"
            );
            // Line 20: non-template class `this->In::IBase::m()` keeps Complete routes
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 20, RefRole::Nns, "In"),
                "A",
                "A::In",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 20, RefRole::Nns, "IBase")),
                RouteState::Complete,
                "NonTmpl this->In::IBase::m() `IBase` keeps Complete route (keys={keys})"
            );
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins WP-5523 template-arg isolation, current-instantiation dependent-base boundary, and decltype reset"
)]
fn wp5523_template_arg_isolation_current_inst_and_decltype_reset() {
    // 1. Template-id first component on a dependent object:
    //    `X` stays `NotInScope` even when its template arguments hold a
    //    qualified name (`N::Y`, `N::M::Z`, `typename T::Arg`, `&N::f<int>`),
    //    while `N`, `Y`, `M`, `Z`, and `f` inside `<...>` keep `Complete` routes.
    let targ_src = "\
namespace N {
  struct Y {};
  namespace M { struct Z {}; }
  template<class U> int fn(U) { return 1; }
}
template<class U> struct X { int k() { return 1; } };
template<int (*F)(int)> struct XF { int k() { return F(0); } };
template<class T> int f_ty(T* p) { return p->X<N::Y>::k(); }
template<class T> int f_dep_arg(T* p) { return p->template X<typename T::Arg>::k(); }
template<class T> int f_int(T* p) { return p->X<int>::k(); }
template<class T> int f_nested(T* p) { return p->template X<N::M::Z>::k(); }
template<class T> int f_nttp(T* p) { return p->XF<&N::fn<int>>::k(); }
struct D : ::X<N::Y>, ::X<int>, ::X<N::M::Z>, ::XF<&N::fn<int>> { using Arg = N::Y; };
int main() {
  D d;
  return f_ty(&d) + f_dep_arg(&d) + f_int(&d) + f_nested(&d) + f_nttp(&d);
}
";
    for keys in [false, true] {
        parse_unit("wp5523_targ_isolation", targ_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // Lines 8..11: X stays NotInScope; line 12: XF stays NotInScope.
            for (line, name) in [(8, "X"), (9, "X"), (10, "X"), (11, "X"), (12, "XF")] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, line, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "line {line} `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 8: N (ord ::->N) and Y (qual N->N::Y) keep Complete routes.
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 8, RefRole::Nns, "N"),
                "::",
                "N",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 8, RefRole::Type, "Y")),
                RouteState::Complete,
                "line 8 `Y` inside X<N::Y> must keep Complete route (keys={keys})"
            );
            // Line 11: N, M, Z inside template X<N::M::Z> keep Complete routes.
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 11, RefRole::Nns, "N"),
                "::",
                "N",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 11, RefRole::Nns, "M")),
                RouteState::Complete,
                "line 11 `M` inside X<N::M::Z> must keep Complete route (keys={keys})"
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 11, RefRole::Type, "Z")),
                RouteState::Complete,
                "line 11 `Z` inside X<N::M::Z> must keep Complete route (keys={keys})"
            );
            // Line 12: N and fn inside XF<&N::fn<int>> keep Complete routes.
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 12, RefRole::Nns, "N"),
                "::",
                "N",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 12, RefRole::Expr, "fn")),
                RouteState::Complete,
                "line 12 `fn` inside XF<&N::fn<int>> must keep Complete route (keys={keys})"
            );
        });
    }

    // 2. Current-instantiation `this->` / `(*this).` boundary:
    //    - WITHOUT dependent bases (`NDB<T>` and `NDB<T>::Nest`): namespace and
    //      template-id qualifiers keep Complete routes (matching requalification).
    //    - WITH dependent bases (`DB<T> : T`, `DB<T>::Nest : T`, and through a
    //      current-instantiation base `DBViaCur<T> : Mid` where `Mid : T`): both
    //      identifier (`Base`, `In::IBase`) and template-id (`X<int>`, `X<N::Y>`)
    //      first components stay `NotInScope` (while `N` and `Y` inside `X<N::Y>`
    //      keep `Complete` routes).
    let cur_inst_src = "\
namespace A {
  struct Base { int m() { return 1; } };
  namespace In { struct IBase { int m() { return 2; } }; struct Y {}; }
  template<class U> struct X { int k() { return 3; } };

  template<class T> struct NDB : Base, In::IBase, X<In::Y> {
    int g() { return this->Base::m(); }
    int h() { return this->In::IBase::m(); }
    int i() { return (*this).In::IBase::m(); }
    int t() { return this->X<In::Y>::k(); }
    struct Nest : In::IBase { int j() { return this->In::IBase::m(); } };
  };

  template<class T> struct DB : T {
    int h() { return this->In::IBase::m(); }
    int t_int() { return this->X<int>::k(); }
    int t_ty() { return this->X<In::Y>::k(); }
    struct Nest : T { int j() { return this->Base::m(); } };
    struct Mid : T {};
    struct ViaCur : Mid { int v() { return this->In::IBase::m(); } };
  };

  struct Both : Base, In::IBase, X<int>, X<In::Y> {};
}
int main() {
  A::NDB<int> n; A::NDB<int>::Nest ne;
  A::DB<A::Both> d; A::DB<A::Both>::Nest dn; A::DB<A::Both>::ViaCur dv;
  return n.g() + n.h() + n.i() + n.t() + ne.j()
       + d.h() + d.t_int() + d.t_ty() + dn.j() + dv.v();
}
";
    for keys in [false, true] {
        parse_unit("wp5523_cur_inst_boundary", cur_inst_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;

            // NDB (no dependent bases):
            // Line 7: this->Base::m() found in class -> NotInScope
            assert_eq!(
                refs.route_state(find_row(ast, sm, 7, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "NDB this->Base::m() stays NotInScope (keys={keys})"
            );
            // Lines 8, 9, 11: this->In::IBase::m(), (*this).In::IBase::m(), Nest -> Complete!
            for line in [8, 9, 11] {
                let ins = find_rows(ast, sm, line, RefRole::Nns, "In");
                let in_row = *ins.last().expect("In row");
                assert_single_ord_route(ast, in_row, "A", "A::In", false, &[]);
                let ibases = find_rows(ast, sm, line, RefRole::Nns, "IBase");
                let ibase_row = *ibases.last().expect("IBase row");
                assert_eq!(
                    refs.route_state(ibase_row),
                    RouteState::Complete,
                    "NDB line {line} `IBase` must keep Complete route (keys={keys})"
                );
            }
            // Line 10: NDB this->X<In::Y>::k() -> In and Y keep Complete routes.
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 10, RefRole::Nns, "In"),
                "A",
                "A::In",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 10, RefRole::Type, "Y")),
                RouteState::Complete,
                "NDB line 10 `Y` must keep Complete route (keys={keys})"
            );

            // DB (with dependent bases):
            // Line 15: DB this->In::IBase::m() -> In and IBase stay NotInScope.
            for name in ["In", "IBase"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 15, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "DB line 15 `{name}` must stay NotInScope (keys={keys})"
                );
            }
            // Line 16: DB this->X<int>::k() -> X stays NotInScope.
            assert_eq!(
                refs.route_state(find_row(ast, sm, 16, RefRole::Nns, "X")),
                RouteState::NotInScope,
                "DB line 16 `X` must stay NotInScope (keys={keys})"
            );
            // Line 17: DB this->X<In::Y>::k() -> X NotInScope, In and Y Complete.
            assert_eq!(
                refs.route_state(find_row(ast, sm, 17, RefRole::Nns, "X")),
                RouteState::NotInScope,
                "DB line 17 `X` must stay NotInScope (keys={keys})"
            );
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 17, RefRole::Nns, "In"),
                "A",
                "A::In",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 17, RefRole::Type, "Y")),
                RouteState::Complete,
                "DB line 17 `Y` inside X<In::Y> must keep Complete route (keys={keys})"
            );
            // Line 18: DB::Nest this->Base::m() -> Base NotInScope.
            assert_eq!(
                refs.route_state(find_row(ast, sm, 18, RefRole::Nns, "Base")),
                RouteState::NotInScope,
                "DB::Nest line 18 `Base` must stay NotInScope (keys={keys})"
            );
            // Line 20: DB::ViaCur (base Mid : T) this->In::IBase::m() -> In and IBase NotInScope.
            for name in ["In", "IBase"] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 20, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "DB::ViaCur line 20 `{name}` must stay NotInScope (keys={keys})"
                );
            }
        });
    }

    // 3. Decltype first component after `->` must reset member-qualifier state
    //    so a subsequent ordinary namespace-qualified name keeps its routes.
    let decltype_src = "\
namespace N { struct B { static int s() { return 3; } }; }
struct S { int m() { return 1; } };
template<class T> int f(T* p) {
  int a = p->decltype(T())::m();
  return a + N::B::s();
}
int main() { S s; return f(&s); }
";
    for keys in [false, true] {
        parse_unit("wp5523_decltype_reset", decltype_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;
            assert_single_ord_route(
                ast,
                find_row(ast, sm, 5, RefRole::Nns, "N"),
                "::",
                "N",
                false,
                &[],
            );
            assert_eq!(
                refs.route_state(find_row(ast, sm, 5, RefRole::Nns, "B")),
                RouteState::Complete,
                "N::B::s() after p->decltype(T())::m() must keep Complete route on B (keys={keys})"
            );
        });
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "pins WP-5523 current-instantiation context rule, shadow preservation, 66-deep cap, nested/local classes, and decltype inner lookup"
)]
fn wp5523_current_inst_context_rule_and_edge_pins() {
    // 1. Forward-declared (undefined) member class `Node`: `head->Base::m()` plus
    //    alias, typedef, using-directive, template-id, and namespace first
    //    components all stay `NotInScope` (cannot rely on definition-time lookup
    //    before `Node` is defined as `: T`).
    let undef_member_src = "\
namespace UDir { struct UB { int m() { return 1; } }; }
namespace A {
  using namespace UDir;
  struct Base { int m() { return 1; } };
  using AL = Base;
  typedef Base TD;
  namespace In { struct IB { int m() { return 1; } }; }
  template<class U> struct TB { int m() { return 1; } };
  template<class T> class Map {
    struct Node;
    Node* head;
  public:
    Map(Node* n) : head(n) {}
    int first() {
      return head->Base::m() + head->AL::m() + head->TD::m()
           + head->UB::m() + head->TB<int>::m() + head->In::IB::m();
    }
    static Node* mk();
  };
  template<class T> struct Map<T>::Node : T {};
  template<class T> typename Map<T>::Node* Map<T>::mk() { static Node n; return &n; }
  struct OB { int m() { return 2; } };
  struct Val : Base, UDir::UB, TB<int>, In::IB, OB { using Base = OB; };
}
int main() { A::Map<A::Val> m(A::Map<A::Val>::mk()); return m.first(); }
";
    for keys in [false, true] {
        parse_unit("wp5523_undef_member", undef_member_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;
            for (line, name) in [
                (15, "Base"),
                (15, "AL"),
                (15, "TD"),
                (16, "UB"),
                (16, "TB"),
                (16, "In"),
                (16, "IB"),
            ] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, line, RefRole::Nns, name)),
                    RouteState::NotInScope,
                    "undefined member class line {line} `{name}` must stay NotInScope (keys={keys})"
                );
            }
        });
    }

    // 2. Defined member class `K` of a class template accessed via `k->` from
    //    the enclosing template `O<T>` (not inside `K`, so `K` can be
    //    explicitly specialized): `k->AL::m()` and `k->In::IB::m()` stay `NotInScope`.
    let def_member_src = "\
namespace A {
  struct Base { int m() { return 1; } };
  using AL = Base;
  namespace In { struct IB { int m() { return 1; } }; }
  struct OB { int m() { return 2; } };
  template<class T> struct O {
    struct K : Base, In::IB {};
    int f(K* k) { return k->AL::m(); }
    int g(K* k) { return k->In::IB::m(); }
  };
  template<> struct O<int>::K : Base, In::IB, OB { typedef OB AL; struct In { typedef OB IB; }; };
}
int main() { A::O<int>::K k; A::O<int> o; return o.f(&k) + o.g(&k); }
";
    for keys in [false, true] {
        parse_unit(
            "wp5523_def_member_non_enclosing",
            def_member_src,
            "-std=c++20",
            keys,
            &[],
            |fe| {
                let (ast, sm) = (fe.ast, fe.sm);
                let refs = &ast.written_refs;
                for (line, name) in [(8, "AL"), (9, "In"), (9, "IB")] {
                    assert_eq!(
                        refs.route_state(find_row(ast, sm, line, RefRole::Nns, name)),
                        RouteState::NotInScope,
                        "non-enclosing member class line {line} `{name}` must stay NotInScope (keys={keys})"
                    );
                }
            },
        );
    }

    // 3. Template-id first component found through a class-scope using-declaration
    //    in `K` preserves `found=O::K::X` on `this->`, `k->template`, and `k.template`.
    let shadow_src = "\
namespace N { template<class U> struct X { int k() { return 1; } }; }
struct B { template<class U> using X = N::X<U>; };
template<class T> struct O {
  struct K : N::X<int>, B { using B::X; int s() { return this->X<int>::k(); } };
  int g(K* k) { return k->template X<int>::k(); }
  int h(K& k) { return k.template X<int>::k(); }
};
int main() { O<char> o; O<char>::K k; return o.g(&k) + o.h(k) + k.s(); }
";
    for keys in [false, true] {
        parse_unit("wp5523_member_tmpl_using_shadow", shadow_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;
            for line in [4, 5, 6] {
                let id = find_row(ast, sm, line, RefRole::Nns, "X");
                let r = refs.get(id);
                let found =
                    r.found.expect("template-id first component must preserve found= shadow");
                assert_eq!(
                    ast.decls.get(found).kind(),
                    DeclKind::UsingShadow,
                    "line {line} `X` found= must be UsingShadow (keys={keys})"
                );
                assert_eq!(
                    line_col(sm, ast.decls.get(found).loc()).0,
                    4,
                    "line {line} `X` found= must point to `using B::X` on line 4 (keys={keys})"
                );
            }
        });
    }

    // 4. Depth cap fail-closed: 66-deep member-class chain (`M0 : T`, ..., `M65 : M64`):
    //    both `f(M65* k)` and `g(M3* k)` stay `NotInScope`.
    let mut deep_src = String::from(
        "namespace A {\n\
         struct IB { int m() { return 1; } };\n\
         struct OB { int m() { return 2; } };\n\
         template<class T> struct O {\n\
           struct M0 : T {};\n",
    );
    for i in 1..66 {
        use std::fmt::Write as _;
        let _ = writeln!(deep_src, "  struct M{i} : M{} {{}};", i - 1);
    }
    deep_src.push_str(
        "  int f(M65* k) { return k->IB::m(); }\n\
           int g(M3* k) { return k->IB::m(); }\n\
         };\n\
         struct Other : IB, OB { typedef OB IB; };\n\
         }\n\
         int main() { A::O<A::Other>::M65 k; A::O<A::Other>::M3 j; A::O<A::Other> o; return o.f(&k) + o.g(&j); }\n",
    );
    for keys in [false, true] {
        parse_unit("wp5523_deep_chain_fail_closed", &deep_src, "-std=c++20", keys, &[], |fe| {
            let (ast, sm) = (fe.ast, fe.sm);
            let refs = &ast.written_refs;
            for line in [71, 72] {
                assert_eq!(
                    refs.route_state(find_row(ast, sm, line, RefRole::Nns, "IB")),
                    RouteState::NotInScope,
                    "deep chain line {line} `IB` must stay NotInScope (keys={keys})"
                );
            }
        });
    }

    // 5. Nested & local classes under the one rule:
    //    - `O<T>::C : Base, TB<T>` (dependent base `TB<T>`): `this->AL::m()`, `this->AT<T>::m()` NotInScope.
    //    - `O<T>::D : Base, TB<int>` (all non-dependent bases): `this->AT<int>::m()` Complete.
    //    - `loc<T>()::L : Base` (all non-dependent bases): `this->AL::m()` Complete.
    let nested_local_src = "\
namespace A {
  struct Base { int m() { return 1; } };
  using AL = Base;
  template<class U> struct TB { int m() { return 2; } };
  template<class U> using AT = TB<U>;
  template<class T> struct O {
    struct C : Base, TB<T> {
      int a() { return this->AL::m(); }
      int b() { return this->AT<T>::m(); }
    };
    struct D : Base, TB<int> {
      int c() { return this->AT<int>::m(); }
    };
  };
  template<class T> int loc() {
    struct L : Base { int d() { return this->AL::m(); } };
    return L().d();
  }
}
int main() { A::O<int>::C c; A::O<int>::D d; return c.a() + c.b() + d.c() + A::loc<int>(); }
";
    for keys in [false, true] {
        parse_unit(
            "wp5523_nested_and_local_classes",
            nested_local_src,
            "-std=c++20",
            keys,
            &[],
            |fe| {
                let (ast, sm) = (fe.ast, fe.sm);
                let refs = &ast.written_refs;
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 8, RefRole::Nns, "AL")),
                    RouteState::NotInScope,
                    "C : Base, TB<T> this->AL::m() must stay NotInScope (keys={keys})"
                );
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 9, RefRole::Nns, "AT")),
                    RouteState::NotInScope,
                    "C : Base, TB<T> this->AT<T>::m() must stay NotInScope (keys={keys})"
                );
                assert_single_ord_route(
                    ast,
                    find_row(ast, sm, 12, RefRole::Nns, "AT"),
                    "A",
                    "A::AT",
                    false,
                    &[],
                );
                assert_single_ord_route(
                    ast,
                    find_row(ast, sm, 16, RefRole::Nns, "AL"),
                    "A",
                    "A::AL",
                    false,
                    &[],
                );
            },
        );
    }

    // 6. No look-through of current-instantiation member-class bases (`C : M`, `R : L`)
    //    AND suspend/restore around `decltype(...)` inner qualified names (`N::mk()`).
    let member_base_and_decltype_src = "\
namespace N { struct Y {}; struct B { int m() { return 1; } }; B mk(); }
namespace A {
  namespace In { struct IB { int m() { return 1; } }; }
  struct Base { int m() { return 1; } };
  template<class U> struct TB { int m() { return 1; } };
  template<class U> using AT = TB<U>;
  template<class T> struct O {
    struct M : Base, In::IB, TB<int> {};
    struct C : M { int a() { return this->In::IB::m(); } int b() { return this->AT<int>::m(); } };
  };
  template<class T> int loc() {
    struct L : T {};
    struct R : L { int d() { return this->In::IB::m(); } int e() { return this->TB<int>::m(); } };
    return R().d();
  }
  template<class T> int dt(T* p) { return p->decltype(N::mk())::m(); }
  template<class T> int dt2(T* p) { return p->decltype(N::B())::B::m(); }
  template<class T> struct Z : T { int q() { return this->template TB<N::Y>::m() + this->decltype(N::mk())::m(); } };
}
";
    for keys in [false, true] {
        parse_unit(
            "wp5523_member_base_no_lookthrough_and_decltype_inner",
            member_base_and_decltype_src,
            "-std=c++20",
            keys,
            &[],
            |fe| {
                let (ast, sm) = (fe.ast, fe.sm);
                let refs = &ast.written_refs;
                for (line, name) in
                    [(9, "In"), (9, "IB"), (9, "AT"), (13, "In"), (13, "IB"), (13, "TB")]
                {
                    assert_eq!(
                        refs.route_state(find_row(ast, sm, line, RefRole::Nns, name)),
                        RouteState::NotInScope,
                        "member-class base line {line} `{name}` must stay NotInScope (keys={keys})"
                    );
                }
                // `p->decltype(N::mk())::m()`, `p->decltype(N::B())::B::m()`, `this->decltype(N::mk())::m()`:
                // inner `N` and `mk` keep Complete routes (kills removing decltype suspend/restore).
                assert_single_ord_route(
                    ast,
                    find_row(ast, sm, 16, RefRole::Nns, "N"),
                    "::",
                    "N",
                    false,
                    &[],
                );
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 16, RefRole::Expr, "mk")),
                    RouteState::Complete,
                    "line 16 `mk` inside decltype(N::mk()) must keep Complete route (keys={keys})"
                );
                assert_single_ord_route(
                    ast,
                    find_row(ast, sm, 17, RefRole::Nns, "N"),
                    "::",
                    "N",
                    false,
                    &[],
                );
                let line18_ns = find_rows(ast, sm, 18, RefRole::Nns, "N");
                assert_eq!(
                    line18_ns.len(),
                    2,
                    "line 18 has two `N` rows (TB<N::Y> and decltype(N::mk()))"
                );
                for rid in line18_ns {
                    assert_single_ord_route(ast, rid, "::", "N", false, &[]);
                }
                assert_eq!(
                    refs.route_state(find_row(ast, sm, 18, RefRole::Expr, "mk")),
                    RouteState::Complete,
                    "line 18 `mk` inside this->decltype(N::mk()) must keep Complete route (keys={keys})"
                );
            },
        );
    }
}

/// What the forms of [`ELABORATED_FORMS`] name.
const ELABORATED_PROLOGUE: &str = "struct S { int v; }; class C {}; union U { int a; }; \
    enum E { e0 }; enum class G { g0 }; enum O : int; struct T1 {}; \
    struct H { int v; }; int H(const char *, struct H *); struct V {}; int V; \
    typedef struct T T; struct T {}; \
    namespace n { struct I {}; struct J {}; int J(int); } using n::I; using n::J;";

/// A form of an elaborated-type-specifier: its name, a directive, the
/// specifier written with the directive's macro (or with what else may hide
/// the keyword from a reader of the text), and the plain one.
const ELABORATED_FORMS: &[(&str, &str, &str, &str)] = &[
    ("struct", "#define N S", "struct N *p;", "struct S *p;"),
    ("class", "#define N C", "class N *p;", "class C *p;"),
    ("union", "#define N U", "union N *p;", "union U *p;"),
    ("enum", "#define N E", "enum N x;", "enum E x;"),
    ("scoped-enum", "#define N G", "enum N x;", "enum G x;"),
    ("opaque-enum", "#define N O", "enum N x;", "enum O x;"),
    ("hidden-by-function", "#define N H", "struct N *p;", "struct H *p;"),
    // `statfs` and `stat` of C libraries: a class and a function of one name,
    // both named through one macro.
    (
        "class-and-function-pair",
        "#define N H\n#define SIZE(h) (h).v",
        "namespace m { int f() { struct N h; return ::N(\"\", &h) + SIZE(h); } }",
        "namespace m { int f() { struct H h; return ::H(\"\", &h) + (h).v; } }",
    ),
    ("hidden-by-variable", "#define N V", "struct N *p;", "struct V *p;"),
    ("typedef-of-same-name", "#define N T", "struct N *p;", "struct T *p;"),
    ("using-declaration", "#define N I", "struct N *p;", "struct I *p;"),
    ("using-declaration-pair", "#define N J", "struct N *p;", "struct J *p;"),
    (
        "in-namespace",
        "#define N K",
        "namespace m { struct K {}; struct N *p; }",
        "namespace m { struct K {}; struct K *p; }",
    ),
    (
        "block",
        "#define N S",
        "int f() { struct N s{0}; return s.v; }",
        "int f() { struct S s{0}; return s.v; }",
    ),
    (
        "template",
        "#define N S",
        "template<class T> int g(T) { struct N s{1}; return s.v; } int z = g(1);",
        "template<class T> int g(T) { struct S s{1}; return s.v; } int z = g(1);",
    ),
    (
        "template-argument",
        "#define N S",
        "template<class T> struct W {}; W<struct N> w;",
        "template<class T> struct W {}; W<struct S> w;",
    ),
    ("parameter", "#define N S", "void h(struct N *);", "void h(struct S *);"),
    (
        "cast",
        "#define N S",
        "void *vp; auto q = (struct N *)vp;",
        "void *vp; auto q = (struct S *)vp;",
    ),
    ("alias", "#define N S", "using A = struct N;", "using A = struct S;"),
    ("nested-macro", "#define N M\n#define M S", "struct N *p;", "struct S *p;"),
    ("argument", "#define N(x) x", "struct N(S) *p;", "struct S *p;"),
    ("both-in-argument", "#define N(x) x", "N(struct S) *p;", "struct S *p;"),
    ("keyword-in-body", "#define N(x) struct x", "N(S) *p;", "struct S *p;"),
    ("both-in-body", "#define N struct S", "N *p;", "struct S *p;"),
    ("keyword-macro", "#define N struct", "N S *p;", "struct S *p;"),
    ("empty-macro", "#define N", "struct N S *p;", "struct S *p;"),
    ("paste", "#define N(a, b) a##b", "struct N(T, 1) *p;", "struct T1 *p;"),
    ("line-comment", "", "struct // c\nS *p;", "struct S *p;"),
    ("block-comment", "", "struct /* // */ S *p;", "struct S *p;"),
    ("attribute", "", "struct __attribute__((unused)) S *p;", "struct S *p;"),
    (
        "friend",
        "#define N S",
        "class D { friend struct N; struct N *p; };",
        "class D { friend struct S; struct S *p; };",
    ),
];

/// Runs kiln with the written-reference dump, which checks the invariants,
/// and returns the dump. An error of kiln fails the test.
fn checked_dump(dir: &Path, what: &str, args: &[&str]) -> String {
    checked_run(dir, what, args).0
}

/// The dump of [`checked_dump`] and what kiln writes to stderr.
fn checked_run(dir: &Path, what: &str, args: &[&str]) -> (String, String) {
    let out = Command::new(kiln_bin())
        .current_dir(dir)
        .args(["-std=c++20", TARGET_AARCH64, "-fsyntax-only", "-fkiln-dump-written-refs"])
        .args(args)
        .output()
        .expect("spawn kiln");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(out.status.success(), "{what}: {args:?}: {stderr}");
    (String::from_utf8(out.stdout).unwrap(), stderr)
}

/// The rows of `dump` from line 2 on, without their locations.
fn rows_below_line_1(dump: &str) -> Vec<String> {
    dump.lines()
        .filter(|l| !l.starts_with([' ', '\t']) && !l.starts_with("1:"))
        .filter_map(|l| l.split_once("  "))
        .map(|(_, row)| {
            row.split_whitespace()
                .filter(|w| !w.starts_with("exp=") && !w.starts_with('\''))
                .map(|w| w.split_once('@').map_or(w, |(entity, _)| entity))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// WP-5689: the name after a tag keyword has no routes however the two are
/// written, and invariant P knows it. The row is the plain one's.
#[test]
fn an_elaborated_tag_name_passes_invariant_p_however_it_is_written() {
    let dir = scratch("wp5689_forms");
    for (name, directive, hidden, plain) in ELABORATED_FORMS {
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let [hidden, plain] = [("hidden", hidden), ("plain", plain)].map(|(kind, code)| {
                let file = format!("{name}-{kind}.cpp");
                let text = format!("{ELABORATED_PROLOGUE}\n{directive}\n{code}\n");
                std::fs::write(dir.join(&file), text).unwrap();
                rows_below_line_1(&checked_dump(&dir, name, &[compat, &file]))
            });
            assert!(!plain.is_empty(), "{name} {compat}: no row");
            assert_eq!(hidden, plain, "{name} {compat}");
        }
    }
}

/// WP-5689: a PCH and a module image say which rows are elaborated. The user
/// of the PCH has a row of its own in one unit and none in another.
#[test]
fn a_carried_elaborated_tag_name_passes_invariant_p() {
    let dir = scratch("wp5689_carried");
    std::fs::write(dir.join("use.cpp"), "S after;\n").unwrap();
    std::fs::write(dir.join("no-row.cpp"), "int after;\n").unwrap();
    // A row of the unit comes before the module's: `import` is no prefix.
    std::fs::write(dir.join("before.h"), "struct Before {}; Before *before;\n").unwrap();
    let import = "#include \"before.h\"\nimport m;\nS after;\n";
    std::fs::write(dir.join("import.cpp"), import).unwrap();
    for (name, directive, hidden, _) in ELABORATED_FORMS {
        let header = format!("{name}.h");
        let text = format!("{ELABORATED_PROLOGUE}\n{directive}\n{hidden}\n");
        std::fs::write(dir.join(&header), text).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let pch = format!("{name}.pch");
            let make = ["-std=c++20", TARGET_AARCH64, compat, "-fkiln-written-ref-keys"];
            run_kiln(&dir, &[&make[..], &["-x", "c++-header", &header, "-o", &pch]].concat());
            checked_dump(&dir, name, &[compat, "-include-pch", &pch, "no-row.cpp"]);
            let dump = checked_dump(&dir, name, &[compat, "-include-pch", &pch, "use.cpp"]);
            let prologue = format!("{header}:1:");
            let carried = |l: &str| !l.starts_with("1:") && !l.starts_with(&prologue);
            let found = dump.lines().any(|l| l.contains("  type  ") && carried(l));
            assert!(found, "{name} {compat}: no carried row\n{dump}");
        }
        let module = format!(
            "export module m;\nexport {{ {ELABORATED_PROLOGUE} }}\n{directive}\nexport {{ {hidden} }}\n"
        );
        std::fs::write(dir.join("m.cppm"), module).unwrap();
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2"] {
            let make = ["-std=c++20", TARGET_AARCH64, "-fkiln-bmi-image", kind];
            let source = ["--precompile", "-fkiln-written-ref-keys", "m.cppm", "-o", "m.pcm"];
            run_kiln(&dir, &[&make[..], &source].concat());
            // Without the image the importer parses the module again.
            checked_dump(&dir, name, &["-fmodule-file=m=m.pcm", "import.cpp"]);
        }
        let image = ["-v", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "import.cpp"];
        let (_, notes) = checked_run(&dir, name, &image);
        let from_image = notes.contains("imported 'm' from its declaration image");
        // The image does not carry a name written for a local of a body.
        let local = ["class-and-function-pair", "block"].contains(name);
        assert_eq!(from_image, !local, "{name}: {notes}");
    }
}

/// An elaborated-type-specifier for which the text before its name reads as
/// if no tag keyword stood there, or does not tell: a name, the text, and the
/// text of `n.h`, which it may include.
const SPLIT_SPECIFIERS: &[(&str, &str, &str)] = &[
    ("skipped-group", "struct\n#if 0\nint x;\n#endif\nS *p;", ""),
    ("taken-else", "struct\n#if 0\nint x;\n#else\nS *p;\n#endif", ""),
    ("taken-elif", "struct\n#if 0\nint x;\n#elif 1\nS *p;\n#endif", ""),
    ("taken-if", "struct\n#ifndef X\nS *p;\n#endif", ""),
    ("skipped-else", "struct\n#if 1\n#else\nclass\n#endif\nS *p;", ""),
    ("name-in-include", "struct\n#include \"n.h\"", "S *p;\n"),
    ("keyword-in-include", "#include \"n.h\"\nS *p;", "struct\n"),
    ("digraph-attribute", "struct <:<:x:>:> S *p;", ""),
    ("attribute-over-lines", "struct __attribute__((\nunused\n)) S *p;", ""),
    ("comment-start-in-comment", "struct /* a;\n; /* b */ S *p;", ""),
    ("pragma", "struct\n#pragma x;\nS *p;", ""),
    ("pragma-operator", "struct _Pragma(\"x;\") S *p;", ""),
    ("directive-behind-comment", "struct\n/* a */ #define N ;\nS *p;", ""),
    ("directive-with-comment", "struct\n#define N /* a\n */ ;\nS *p;", ""),
    (
        "url-in-raw-string",
        "S *g(const char *, struct S *);\n\
         S *p = g(R\"(usage:\n  see http://example.org)\", (struct S *)0);",
        "",
    ),
    ("directive-in-raw-string", "const char *r = R\"(\n#define A)\"; struct S *p;", ""),
    ("comment-end-in-line-comment", "struct //*** node ***/\nS *p;", ""),
    ("comment-start-in-literal", "const char *r = \"/*\"; struct // */\nS *p;", ""),
    ("splice-with-blank", "struct // c \\ \n x;\nS *p;", ""),
    ("trigraph-splice", "struct // c ??/\n x;\nS *p;", ""),
    ("macro-named-like-keyword", "#define inline\nstruct inline S *p;", ""),
];

/// WP-5689: no text before an elaborated name decides whether it passes, in
/// the unit that records it or in the user of a PCH or module.
#[test]
fn an_elaborated_name_passes_invariant_p_whatever_text_stands_before_it() {
    let dir = scratch("wp5689_split");
    std::fs::write(dir.join("use.cpp"), "S after;\n").unwrap();
    std::fs::write(dir.join("import.cpp"), "import m;\nS after;\n").unwrap();
    for (name, text, included) in SPLIT_SPECIFIERS {
        std::fs::write(dir.join("n.h"), included).unwrap();
        let header = format!("{name}.h");
        std::fs::write(dir.join(&header), format!("struct S {{ int v; }};\n{text}\n")).unwrap();
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            checked_dump(&dir, name, &[compat, "-trigraphs", "-x", "c++-header", &header]);
            let pch = format!("{name}.pch");
            let make =
                ["-std=c++20", TARGET_AARCH64, "-trigraphs", compat, "-fkiln-written-ref-keys"];
            run_kiln(&dir, &[&make[..], &["-x", "c++-header", &header, "-o", &pch]].concat());
            let dump =
                checked_dump(&dir, name, &[compat, "-trigraphs", "-include-pch", &pch, "use.cpp"]);
            assert!(dump.contains(" in=p@"), "{name} {compat}: no row of `p`\n{dump}");
        }
        let module = format!(
            "export module m;\nexport {{ struct S {{ int v; }}; }}\nexport {{\n{text}\n}}\n"
        );
        std::fs::write(dir.join("m.cppm"), module).unwrap();
        for kind in ["-fkiln-bmi-kind=1", "-fkiln-bmi-kind=2"] {
            let make = ["-std=c++20", TARGET_AARCH64, "-trigraphs", "-fkiln-bmi-image", kind];
            let source = ["--precompile", "-fkiln-written-ref-keys", "m.cppm", "-o", "m.pcm"];
            run_kiln(&dir, &[&make[..], &source].concat());
            checked_dump(&dir, name, &["-trigraphs", "-fmodule-file=m=m.pcm", "import.cpp"]);
        }
        let image = ["-v", "-trigraphs", "-fkiln-bmi-image", "-fmodule-file=m=m.pcm", "import.cpp"];
        let (_, notes) = checked_run(&dir, name, &image);
        assert!(notes.contains("imported 'm' from its declaration image"), "{name}: {notes}");
    }
}

/// Plain names behind text that reads like a tag keyword (`a` to `d`), and
/// names of elaborated-type-specifiers (`e` to `h`).
const ROUTELESS: &str = "\
struct S { int v; };
// a struct
S a;
/* struct */ S b;
#define K struct
S c;
#define N S
N d;
struct S *e;
struct N *f;
struct // c
S *g;
struct __attribute__((unused)) S *h;
";

fn written_ref_options() -> kiln_parse::ParseOptions {
    kiln_parse::ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        verify_written_refs: true,
        ..kiln_parse::ParseOptions::default()
    }
}

/// The lines of the names that invariant P reported to `sink`.
fn invariant_p_lines(sm: &SourceManager, sink: &kiln_diag::MemorySink) -> Vec<u32> {
    let mut lines: Vec<u32> = sink
        .take()
        .into_iter()
        .filter(|d| d.id == Some(kiln_diag::DiagId::drv_verify_written_refs))
        .map(|d| {
            assert!(d.message.contains("invariant P"), "{}", d.message);
            line_col(sm, d.span.lo).0
        })
        .collect();
    lines.sort_unstable();
    lines
}

/// The rows of the names of `a` to `h`. `a` to `d` have routes, `e` to `h`
/// have none.
fn type_rows(refs: &kiln_ast::written_refs::WrittenRefs) -> Vec<WrittenRefId> {
    let types = refs.iter().filter(|(_, r)| r.role == RefRole::Type);
    let named: Vec<WrittenRefId> = types.map(|(id, _)| id).collect();
    assert_eq!(named.len(), 8, "one row for each of `a` to `h`");
    for (k, &id) in named.iter().enumerate() {
        let want = if k < 4 { RouteState::Complete } else { RouteState::NotInScope };
        assert_eq!(refs.route_state(id), want, "row {k}");
    }
    named
}

/// Removes the routes of every type name, as if the recorder had lost them.
fn lose_type_routes(refs: &mut kiln_ast::written_refs::WrittenRefs) {
    for id in type_rows(refs) {
        refs.clear_routes(id);
    }
}

/// The lines that invariant P reports in the unit `text`, after `change` to
/// what the unit recorded.
fn lines_reported_after(text: &str, change: impl FnOnce(&mut kiln_sema::Sema<'_, '_>)) -> Vec<u32> {
    lines_reported_with(text, &written_ref_options(), change, invariant_p_lines)
}

/// [`lines_reported_after`] under `options`, with the lines read by `lines`.
fn lines_reported_with(
    text: &str,
    options: &kiln_parse::ParseOptions,
    change: impl FnOnce(&mut kiln_sema::Sema<'_, '_>),
    lines: impl FnOnce(&SourceManager, &kiln_diag::MemorySink) -> Vec<u32>,
) -> Vec<u32> {
    let sm = SourceManager::new();
    let fid = sm.add_virtual("t.cpp", text.to_owned()).expect("file");
    let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
    let sink = kiln_diag::MemorySink::new();
    let engine = kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink.clone());
    let target =
        kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
    let mut pp = kiln_pp::Preprocessor::new(
        &sm,
        &engine,
        &interner,
        kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
    );
    pp.enter_main_file(fid);
    let (mut sema, _) = kiln_parse::parse_preprocessed_retained(
        pp,
        std::sync::Arc::clone(&interner),
        &engine,
        target,
        options,
        kiln_parse::ConstexprLimits::default(),
        None,
    );
    sema.report_written_ref_faults();
    assert_eq!(engine.error_count(), 0);
    change(&mut sema);
    sema.report_written_ref_faults();
    lines(&sm, &sink)
}

/// WP-5689: the unit that recorded a plain name reports that its routes are
/// missing, whatever the text before the name reads like.
#[test]
fn a_unit_reports_every_plain_name_that_it_recorded_without_routes() {
    // By the line where the name is spelled: that of `d` in the body of `N`.
    let lost = lines_reported_after(ROUTELESS, |sema| lose_type_routes(&mut sema.ast.written_refs));
    assert_eq!(lost, [3, 4, 6, 7]);
}

/// WP-5689: a tentative parse drops rows. What was noted for one does not
/// excuse the row that gets its id: here `h`, replaced by a second `a`.
#[test]
fn a_dropped_elaborated_name_does_not_excuse_the_row_that_gets_its_id() {
    let lost = lines_reported_after(ROUTELESS, |sema| {
        let named = type_rows(&sema.ast.written_refs);
        let last = named[7];
        let mark = kiln_ast::written_refs::RefMark {
            entries: last.index() as u32,
            ..sema.ast.written_refs.mark(sema.ast.decls.len())
        };
        let first = *sema.ast.written_refs.get(named[0]);
        sema.ast.written_refs.truncate(mark);
        let ty = sema.elaborated_tag_type(first.entity.unwrap(), kiln_ast::types::TagKeyword::None);
        let none = kiln_ast::written_refs::RefQualifier::NONE;
        let again =
            sema.note_written_type_found(first.range, Some(ty), None, RefRole::Type, none, None);
        assert_eq!(again, Some(last));
        sema.ast.written_refs.clear_routes(last);
    });
    assert_eq!(lost, [3]);
}

/// Makes a PCH of `header`, changes what its written references are after the
/// restore, and continues with `main`. Returns the lines that invariant P
/// reports and what `read` finds in the finished unit.
fn use_pch<R>(
    label: &str,
    header: &str,
    main: &str,
    change: impl FnOnce(&mut kiln_ast::written_refs::WrittenRefs),
    read: impl FnOnce(&Ast) -> R,
) -> (Vec<u32>, R) {
    let dir = scratch(label);
    let path = dir.join("h.h");
    std::fs::write(&path, header).unwrap();
    let make = ["-std=c++20", TARGET_AARCH64, "-fkiln-written-refs", "-fkiln-pch-snapshot"];
    let path = path.to_str().unwrap();
    run_kiln(&dir, &[&make[..], &["-x", "c++-header", path, "-o", "h.pch"]].concat());

    let pch = std::fs::read(dir.join("h.pch")).unwrap();
    let layout = kiln_driver::pch_fuzz::layout(&pch).expect("pch layout");
    let section = &pch[layout.snapshot().expect("snapshot section")];
    let roots = kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut reader = kiln_snap::Reader::new(&section[roots..]);
    let sm: SourceManager = reader.get().expect("SourceManager");
    let interner: std::sync::Arc<kiln_source::symbol::Interner> = reader.get().expect("Interner");
    let sink = kiln_diag::MemorySink::new();
    let options = kiln_diag::DiagOptions::default();
    let mut engine = kiln_diag::DiagEngine::new(&sm, &options, sink.clone());
    engine.snap_restore(&mut reader).expect("DiagEngine");
    let mut pp = kiln_pp::Preprocessor::new(
        &sm,
        &engine,
        &interner,
        kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20),
    );
    pp.snap_restore(&mut reader).expect("Preprocessor");
    let popts = written_ref_options();
    let target =
        kiln_sema::target::Target::from_triple("aarch64-unknown-linux-gnu").expect("target");
    let mut sema = kiln_parse::new_sema(
        std::sync::Arc::clone(&interner),
        &engine,
        target.clone(),
        &popts,
        kiln_parse::ConstexprLimits::default(),
    );
    sema.snap_restore(&mut reader).expect("Sema");
    change(&mut sema.ast.written_refs);
    let main = sm.add_virtual("use.cpp", main.to_owned()).expect("main file");
    pp.enter_next_main_file(main).expect("enter main file");
    let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &popts);
    let found = read(&tu.ast);
    (invariant_p_lines(&sm, &sink), found)
}

/// WP-5689: the user of a PCH reports the same names as the unit that
/// recorded them (above), and none if nothing is lost.
#[test]
fn the_user_of_a_pch_reports_every_plain_name_that_lost_its_routes() {
    for (main, name) in [("S after;\n", "own-row"), ("int after;\n", "no-own-row")] {
        let label = format!("wp5689_lost_{name}");
        let (lines, ()) = use_pch(&label, ROUTELESS, main, |_| (), |_| ());
        assert!(lines.is_empty(), "{name}: {lines:?}");
        let (lines, ()) = use_pch(&label, ROUTELESS, main, lose_type_routes, |_| ());
        assert_eq!(lines, [3, 4, 6, 7], "{name}");
    }
}

/// Plain names after words that no tag keyword can precede, one on each line
/// that ends in `// plain`, among elaborated ones.
const AFTER_WORDS: &str = "\
namespace std {
template<class R, class...> struct coroutine_traits { using promise_type = typename R::promise_type; };
template<class = void> struct coroutine_handle {
  static coroutine_handle from_address(void *) { return {}; }
  operator coroutine_handle<>() const { return {}; }
};
}
struct A {
  bool await_ready() noexcept { return true; }
  void await_suspend(std::coroutine_handle<>) noexcept {}
  void await_resume() noexcept {}
};
struct S { int v; explicit constexpr operator bool() const { return true; } };
struct Q {
  operator
    S(); // plain
  friend
    S // plain
    mk(Q);
  friend struct S;
};
bool conj(bool b) { return b and
    S{1}; } // plain
bool disj(bool b) { return b or
    S{1}; } // plain
bool neg() { return not
    S{1}; } // plain
int label(int n) {
  switch (n) { case
    S{4}.v: // plain
    return 1; }
  return sizeof(struct S);
}
struct Task {
  struct promise_type {
    Task get_return_object() { return {}; }
    A initial_suspend() { return {}; } // plain
    A final_suspend() noexcept { return {}; } // plain
    A yield_value( // plain
      S) { return {}; } // plain
    void return_value(
      S) {} // plain
    void unhandled_exception() {}
  };
};
Task co() { // plain
  co_yield
    S{1}; // plain
  co_return
    S{2}; // plain
}
struct S *elaborated;
";

/// WP-5689: no word before a plain name excuses it, in its own unit or in the
/// user of a PCH.
#[test]
fn a_plain_name_without_routes_is_reported_after_any_word() {
    let plain: Vec<u32> = (1..)
        .zip(AFTER_WORDS.lines())
        .filter(|(_, line)| line.ends_with("// plain"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(plain.len(), 14);
    let lose = |refs: &mut kiln_ast::written_refs::WrittenRefs| {
        let types = refs.iter().filter(|(_, r)| r.role == RefRole::Type);
        for id in types.map(|(id, _)| id).collect::<Vec<_>>() {
            refs.clear_routes(id);
        }
    };
    let own = lines_reported_after(AFTER_WORDS, |sema| lose(&mut sema.ast.written_refs));
    assert_eq!(own, plain);
    let (carried, ()) = use_pch("wp5689_words", AFTER_WORDS, "int after;\n", lose, |_| ());
    assert_eq!(carried, plain);
}

/// Specifiers of one declarator and of several. A line that ends in `// lost`
/// holds a name that needs a route set.
const SHARED: &str = "\
struct S { int v; };
enum E { zero };
using U = int;
template<class T> struct B {};
template<class T> concept C = true;
struct O { struct T {}; };
S one; // lost
S a, b; // lost
E c, *d; // lost
const U &e = 0, &f = 1; // lost
B<int> g, h; // lost
C auto i = 1, j = 2; // lost
O::T k, l; // lost
struct S m, o;
struct D {
  static int fn();
  decltype(fn()) p, q; // lost
  S r, *s; // lost
};
typedef S V, *W; // lost
void body() {
  S t, u[2]; // lost
  struct S w, x;
}
";

/// Removes the routes of every row, as if the recorder had lost them.
fn lose_all_routes(refs: &mut kiln_ast::written_refs::WrittenRefs) {
    for id in refs.iter().map(|(id, _)| id).collect::<Vec<_>>() {
        refs.clear_routes(id);
    }
}

/// WP-6577: a name in a specifier that several declarators share needs its
/// route set like any other, in its own unit and in the user of a PCH.
#[test]
fn a_shared_name_without_routes_is_reported() {
    let lost: Vec<u32> = (1..)
        .zip(SHARED.lines())
        .filter(|(_, line)| line.ends_with("// lost"))
        .map(|(n, _)| n)
        .collect();
    assert_eq!(lost.len(), 11);
    let own = lines_reported_after(SHARED, |sema| {
        let refs = &mut sema.ast.written_refs;
        let shared = |(_, r): &(WrittenRefId, &kiln_ast::written_refs::WrittenRef)| {
            r.flags & kiln_ast::written_refs::REF_GROUP != 0
        };
        assert_eq!(refs.iter().filter(shared).count(), 13);
        lose_all_routes(refs);
    });
    assert_eq!(own, lost);
    let (carried, ()) = use_pch("wp6577_shared", SHARED, "int after;\n", lose_all_routes, |_| ());
    assert_eq!(carried, lost);
}

/// WP-6577: a substitution row whose entry was reached through an alias
/// expansion needs its route set like the other rows of its key. Rows that are
/// still dependent, or chose a built-in operator, need none.
#[test]
fn an_expanded_substitution_row_without_routes_is_reported() {
    use kiln_ast::written_refs::{SPEC_BUILTIN, SUBST_DEPENDENT, SUBST_EXPANDED};
    let text = "\
template<class T> using A = decltype(
  f(T()));
template<class U> A<U> h(U);
int h(...);
int a = h(0);
";
    let options = kiln_parse::ParseOptions { written_ref_keys: true, ..written_ref_options() };
    // A row changed by hand fails other checks of its key too.
    let of_p = |sm: &SourceManager, sink: &kiln_diag::MemorySink| -> Vec<u32> {
        let faults = sink.take().into_iter().filter(|d| d.message.contains("invariant P"));
        faults.map(|d| line_col(sm, d.span.lo).0).collect()
    };
    for (flags, want) in [
        (0, &[2][..]),
        (SUBST_EXPANDED, &[2]),
        (SUBST_DEPENDENT, &[]),
        (SPEC_BUILTIN, &[]),
        (SUBST_EXPANDED | SUBST_DEPENDENT, &[]),
        (SUBST_EXPANDED | SPEC_BUILTIN, &[]),
    ] {
        let lost = lines_reported_with(
            text,
            &options,
            |sema| {
                let refs = &mut sema.ast.written_refs;
                let keys: Vec<_> = refs.subst_keys().map(|(id, _)| id).collect();
                let mut failed = 0;
                for key in keys {
                    for row in refs.subst_rows_mut(key) {
                        if row.flags & kiln_ast::written_refs::REF_UNRESOLVED != 0 {
                            assert!(row.routes.is_some());
                            row.routes = None;
                            row.flags |= flags;
                            failed += 1;
                        }
                    }
                }
                assert_eq!(failed, 1, "the failed call of `f` under `A<int>`");
            },
            of_p,
        );
        assert_eq!(lost, want, "{flags:#x}");
    }
}

/// For each named declaration that holds a `Type` row, whether the row is
/// noted as the name of an elaborated-type-specifier.
fn elaborated_by_holder(ast: &Ast) -> Vec<(String, bool)> {
    let refs = &ast.written_refs;
    refs.iter()
        .filter(|(_, r)| r.role == RefRole::Type)
        .map(|(id, r)| (decl_name(ast, r.enclosing.unwrap()), refs.is_elaborated_tag(id)))
        .collect()
}

fn holders(want: &[(&str, bool)]) -> Vec<(String, bool)> {
    want.iter().map(|&(name, elaborated)| (name.to_owned(), elaborated)).collect()
}

/// WP-5689: what is noted for a row of a PCH holds for that row alone. The
/// first row of the user, which follows the last one of the PCH, is its own.
/// An elaborated name that has a route set is not noted (`q`, `d`).
#[test]
fn a_row_after_a_pch_is_noted_apart_from_the_carried_ones() {
    let header = "struct S { int v; };\n#define N S\nN a1;\nstruct N *a2;\n\
        template<class T> T a3(T);\nstruct N *a4;\n\
        namespace n { struct I {}; }\nusing n::I;\nstruct I *u;\nstruct n::I *q;\n\
        namespace k { struct J {}; }\nusing namespace k;\nstruct J *d;\n";
    let main = "N b1;\nN b2;\nstruct N *b3;\nN b4;\n";
    let (lines, noted) = use_pch("wp5689_after_pch", header, main, |_| (), elaborated_by_holder);
    assert!(lines.is_empty(), "{lines:?}");
    let want = [
        ("a1", false),
        ("a2", true),
        ("a3", false),
        ("", false),
        ("a4", true),
        ("u", true),
        ("q", false),
        ("d", false),
        ("b1", false),
        ("b2", false),
        ("b3", true),
        ("b4", false),
    ];
    assert_eq!(noted, holders(&want));
}

/// WP-5689: the rows of several module images get new ids between the rows of
/// the importer, and each keeps what its own unit noted. `mb` reaches the
/// importer twice: by itself and through `ma`, whose image does not carry the
/// rows of `mb`. An elaborated name with a route set is not noted (`q`, `d`).
#[test]
fn rows_of_module_images_keep_what_their_unit_noted() {
    let dir = scratch("wp5689_images");
    let unit = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    unit(
        "mb.cppm",
        "export module mb;\nexport struct SB {};\n#define N SB\n\
         export N b1;\nexport struct N *b2;\nexport N b3;\n",
    );
    unit(
        "ma.cppm",
        "export module ma;\nexport import mb;\nexport struct SA {};\n#define N SA\n\
         export struct N *a1;\nexport N a2;\nexport namespace n { struct I {}; }\n\
         export struct n::I *q;\nexport using namespace n;\nexport struct I *d;\n",
    );
    unit(
        "import.cpp",
        "struct S {};\n#define N S\nstruct N *c1;\nimport ma;\nN c2;\nN c3;\nimport mb;\n\
         N c4;\nstruct N *c5;\n",
    );
    let make = ["-std=c++20", TARGET_AARCH64, "-fkiln-bmi-image", "-fkiln-written-refs"];
    let build = |module: &str, more: &[&str]| {
        let (source, pcm) = (format!("{module}.cppm"), format!("{module}.pcm"));
        run_kiln(&dir, &[&make[..], more, &["--precompile", &source, "-o", &pcm]].concat());
    };
    build("mb", &[]);
    build("ma", &["-fmodule-file=mb=mb.pcm"]);
    let modules = ["-fmodule-file=ma=ma.pcm", "-fmodule-file=mb=mb.pcm"];
    let run = [&["-v", "-fkiln-bmi-image"][..], &modules, &["import.cpp"]].concat();
    let (_, stderr) = checked_run(&dir, "modules", &run);
    for module in ["ma", "mb"] {
        let note = format!("imported '{module}' from its declaration image");
        assert!(stderr.contains(&note), "{stderr}");
    }

    let path = |name: &str| dir.join(name).to_str().unwrap().to_owned();
    let args = [
        "-std=c++20".to_owned(),
        TARGET_AARCH64.to_owned(),
        "-fkiln-bmi-image".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fmodule-file=ma={}", path("ma.pcm")),
        format!("-fmodule-file=mb={}", path("mb.pcm")),
        path("import.cpp"),
    ];
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, |fe| elaborated_by_holder(fe.ast)).unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    let mut noted = report.value.unwrap();
    // The order of the two modules' rows is that of their images.
    noted.sort();
    let want = [
        ("a1", true),
        ("a2", false),
        ("b1", false),
        ("b2", true),
        ("b3", false),
        ("c1", true),
        ("c2", false),
        ("c3", false),
        ("c4", false),
        ("c5", true),
        ("d", false),
        ("q", false),
    ];
    assert_eq!(noted, holders(&want));
}
