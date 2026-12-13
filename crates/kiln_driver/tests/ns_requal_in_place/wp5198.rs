//! Split redeclaration detail queries on split requalification sessions
//! (WP-5198).

use std::path::Path;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{
    NamespaceLookupAt, NewNs, NsCounterfactual, NsRef, SplitRedeclaration, SplitRedeclarations,
    SplitSegment, SplitSide, split_decl_file_spans,
};
use kiln_ast::templates::SpecKind;
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_driver::{
    MemberDeclaratorForm, OpeningWrapSegment, RequalReason, RequalSession, requal_admissible,
    respell_admissible, respell_admissible_projected, respell_member_declarator_admissible,
};
use kiln_source::{Loc, Span};

use RequalReason as R;

use super::member::clang;
use super::*;

fn entry_base_named(fe: &FrontEnd<'_, '_>, file: &str) -> Loc {
    fe.ast
        .namespace_defs()
        .find_map(|n| {
            let (id, _) = fe.sm.offset_of(n.namespace_kw)?;
            Path::new(fe.sm.file_name(id))
                .file_name()
                .is_some_and(|f| f == file)
                .then(|| fe.sm.entry_bounds(n.namespace_kw).map(|(base, _)| base))
                .flatten()
        })
        .unwrap_or_else(|| panic!("missing file {file}"))
}

fn loc_in(fe: &FrontEnd<'_, '_>, file: &str, source: &str, needle: &str, prefix: &str) -> Loc {
    let base = entry_base_named(fe, file);
    let offset = u32::try_from(source.find(needle).unwrap() + prefix.len()).unwrap();
    base.with_offset(offset)
}

fn ref_in_file(
    fe: &FrontEnd<'_, '_>,
    file: &str,
    source: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    let target = loc_in(fe, file, source, needle, prefix);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            let lo = fe.sm.expansion_loc(r.range.lo);
            (r.role == role && fe.sm.offset_of(lo) == fe.sm.offset_of(target)).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row for `{needle}` in {file}"))
}

fn decls_named(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> Vec<DeclId> {
    let sym = fe.ast.symbols().intern(name);
    let mut out: Vec<_> = fe
        .ast
        .decls
        .ids()
        .filter(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == kind && decl.name().as_ident() == Some(sym)
        })
        .collect();
    out.sort_by(|&a, &b| {
        let la = fe.sm.expansion_loc(fe.ast.decls.get(a).loc());
        let lb = fe.sm.expansion_loc(fe.ast.decls.get(b).loc());
        kiln_ast::decl_order::tu_cmp(fe.sm, la, lb)
    });
    out
}

fn expected_span(fe: &FrontEnd<'_, '_>, decl: DeclId) -> Span {
    let spans = split_decl_file_spans(fe.ast, fe.sm, decl);
    let (lo, hi) = spans
        .into_iter()
        .next()
        .flatten()
        .unwrap_or_else(|| panic!("missing split_decl_file_spans for {decl:?}"));
    Span::new(lo, hi)
}

fn span_file_name<'a>(fe: &'a FrontEnd<'a, '_>, span: Span) -> &'a str {
    let (fid, _) = fe.sm.offset_of(span.lo).expect("file loc");
    Path::new(fe.sm.file_name(fid)).file_name().unwrap().to_str().unwrap()
}

fn span_text(fe: &FrontEnd<'_, '_>, span: Span) -> String {
    let (fid_lo, off_lo) = fe.sm.offset_of(span.lo).expect("lo file loc");
    let (fid_hi, off_hi) = fe.sm.offset_of(span.hi).expect("hi file loc");
    assert_eq!(fid_lo, fid_hi, "span endpoints should lie in same file");
    fe.sm.text(fid_lo)[off_lo as usize..off_hi as usize].to_owned()
}

fn entry_for(fe: &FrontEnd<'_, '_>, decl: DeclId, side: SplitSide) -> SplitRedeclaration {
    SplitRedeclaration { decl, span: expected_span(fe, decl), side }
}

fn check_split_function(
    fe: &FrontEnd<'_, '_>,
    header: &str,
    main: &str,
    compat: &str,
    move_header: bool,
) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let tu = NsRef::Real(ast.tu);
    let moved_op = if move_header {
        opening(fe, "lookup.h", "legacy")
    } else {
        opening(fe, "main.cpp", "legacy")
    };
    let session = RequalSession::with_retained_openings(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[moved_op],
        acme,
        &[],
    )
    .unwrap();

    let f_decls = decls_named(fe, "f", DeclKind::Function);
    assert_eq!(f_decls.len(), 2, "c{compat}: expected 2 decls of f");
    let (d_hdr, d_main) = (f_decls[0], f_decls[1]);
    assert_eq!(span_file_name(fe, expected_span(fe, d_hdr)), "lookup.h");
    assert_eq!(span_file_name(fe, expected_span(fe, d_main)), "main.cpp");
    assert!(span_text(fe, expected_span(fe, d_hdr)).contains("int f(int x)"));
    assert!(span_text(fe, expected_span(fe, d_main)).contains("int f(int x)"));

    let (hdr_side, main_side) = if move_header {
        (SplitSide::Moved, SplitSide::Retained)
    } else {
        (SplitSide::Retained, SplitSide::Moved)
    };
    let hdr_entry = entry_for(fe, d_hdr, hdr_side);
    let main_entry = entry_for(fe, d_main, main_side);

    let hdr_call = ref_in_file(fe, "lookup.h", header, "return f(1);", "return ", RefRole::Expr);
    let main_redecl =
        ref_in_file(fe, "main.cpp", main, "int f(int x) { return", "int ", RefRole::Redecl);
    let main_call = ref_in_file(fe, "main.cpp", main, "return f(2);", "return ", RefRole::Expr);
    let tu_nns = ref_in_file(fe, "main.cpp", main, "legacy::f(3)", "", RefRole::Nns);
    let tu_call = ref_in_file(fe, "main.cpp", main, "legacy::f(3)", "legacy::", RefRole::Expr);

    for row in [hdr_call, main_redecl, main_call, tu_nns, tu_call] {
        assert_eq!(
            respell_admissible(&session, row, 0, tu, false),
            Err(R::QualifierUnstable),
            "c{compat} move_header={move_header}: row {row:?} should refuse"
        );
    }
    assert_eq!(
        respell_admissible_projected(&session, tu_call, 1, false),
        Err(R::QualifierUnstable)
    );

    assert_eq!(
        session.split_ref_redeclarations(hdr_call),
        Ok(SplitRedeclarations::Opposite(vec![main_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(main_redecl),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(main_call),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(tu_nns),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry, main_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(tu_call),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry, main_entry]))
    );
    assert_eq!(
        session.split_redeclarations(d_hdr),
        Ok(SplitRedeclarations::Opposite(vec![main_entry]))
    );
    assert_eq!(
        session.split_redeclarations(d_main),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry]))
    );
}

#[test]
fn split_function_across_moving_and_staying_files() {
    const HEADER: &str = "\
namespace legacy {
  int f(int x);
  int use_in_header() { return f(1); }
}
";
    const MAIN: &str = "\
#include \"lookup.h\"
namespace legacy {
  int f(int x) { return x + 1; }
  int use_in_main() { return f(2); }
}
int use_at_tu() { return legacy::f(3); }
";
    let sources = Sources::new(HEADER, MAIN);
    for compat in ["19", "22"] {
        for move_header in [true, false] {
            sources.check(compat, |fe| check_split_function(fe, HEADER, MAIN, compat, move_header));
        }
    }
}

fn check_split_box_template(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    header: &str,
    main: &str,
    compat: &str,
) {
    let tu = NsRef::Real(fe.ast.tu);
    let box_decls = decls_named(fe, "Box", DeclKind::ClassTemplate);
    assert_eq!(box_decls.len(), 2, "c{compat}: expected 2 decls of Box");
    let (box_hdr, box_main) = (box_decls[0], box_decls[1]);
    let box_hdr_entry = entry_for(fe, box_hdr, SplitSide::Moved);
    let box_main_entry = entry_for(fe, box_main, SplitSide::Retained);

    let box_hdr_use = ref_in_file(fe, "lookup.h", header, "Box<T>*", "", RefRole::Template);
    let box_main_redecl =
        ref_in_file(fe, "main.cpp", main, "struct Box { T v; }", "struct ", RefRole::Redecl);
    let box_main_use =
        ref_in_file(fe, "main.cpp", main, "using M = Box<int>;", "using M = ", RefRole::Template);

    for row in [box_hdr_use, box_main_use] {
        assert_eq!(respell_admissible(session, row, 0, tu, false), Err(R::QualifierUnstable));
    }
    assert_eq!(session.projected_ref_owner(box_main_redecl), Err(R::QualifierUnstable));
    assert_eq!(
        respell_admissible_projected(session, box_main_redecl, 0, false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        session.split_ref_redeclarations(box_hdr_use),
        Ok(SplitRedeclarations::Opposite(vec![box_main_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(box_main_redecl),
        Ok(SplitRedeclarations::Opposite(vec![box_hdr_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(box_main_use),
        Ok(SplitRedeclarations::Opposite(vec![box_hdr_entry]))
    );
    assert_eq!(
        session.split_redeclarations(box_hdr),
        Ok(SplitRedeclarations::Opposite(vec![box_main_entry]))
    );
    assert_eq!(
        session.split_redeclarations(box_main),
        Ok(SplitRedeclarations::Opposite(vec![box_hdr_entry]))
    );
}

fn check_split_spec_template(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    header: &str,
    main: &str,
) {
    let ast = fe.ast;
    let tu = NsRef::Real(ast.tu);
    let spec_primary = decls_named(fe, "Spec", DeclKind::ClassTemplate)[0];
    let expl_spec = ast
        .templates
        .specs_of(ast.first(spec_primary))
        .iter()
        .copied()
        .find(|&s| {
            ast.spec_info(s).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
        })
        .expect("explicit specialization Spec<int>");
    let partial_idx = ast.templates.partials_of(ast.first(spec_primary))[0];
    let partial_spec = ast.templates.partial(partial_idx).unwrap().partial;

    let primary_entry = entry_for(fe, spec_primary, SplitSide::Moved);
    let expl_entry = entry_for(fe, expl_spec, SplitSide::Retained);
    let partial_entry = entry_for(fe, partial_spec, SplitSide::Retained);

    let spec_hdr_use = ref_in_file(
        fe,
        "lookup.h",
        header,
        "using H = Spec<char>;",
        "using H = ",
        RefRole::Template,
    );
    let spec_expl_row =
        ref_in_file(fe, "main.cpp", main, "struct Spec<int>", "struct ", RefRole::SpecTarget);
    let spec_partial_row =
        ref_in_file(fe, "main.cpp", main, "struct Spec<T*>", "struct ", RefRole::SpecTarget);
    let spec_mem_row = ref_in_file(
        fe,
        "main.cpp",
        main,
        "legacy::Spec<T>::m()",
        "legacy::Spec<T>::",
        RefRole::Redecl,
    );
    let spec_inst_row =
        ref_in_file(fe, "main.cpp", main, "legacy::Spec<double>;", "legacy::", RefRole::SpecTarget);

    assert_eq!(
        respell_admissible_projected(session, spec_hdr_use, 0, false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(respell_admissible(session, spec_expl_row, 0, tu, false), Err(R::QualifierUnstable));
    assert_eq!(
        respell_admissible(session, spec_partial_row, 0, tu, false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        respell_member_declarator_admissible(
            session,
            spec_mem_row,
            1,
            NsRef::New(0),
            MemberDeclaratorForm::Unrooted,
        ),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        respell_admissible(session, spec_inst_row, 1, NsRef::New(0), false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        session.split_ref_redeclarations(spec_hdr_use),
        Ok(SplitRedeclarations::Opposite(vec![expl_entry, partial_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(spec_expl_row),
        Ok(SplitRedeclarations::Opposite(vec![primary_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(spec_partial_row),
        Ok(SplitRedeclarations::Opposite(vec![primary_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(spec_mem_row),
        Ok(SplitRedeclarations::Opposite(vec![primary_entry, expl_entry, partial_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(spec_inst_row),
        Ok(SplitRedeclarations::Opposite(vec![primary_entry, expl_entry, partial_entry]))
    );
}

#[test]
fn split_class_template_redeclaration_and_specialization_across_files() {
    const HEADER: &str = "\
namespace legacy {
  template<class T> struct Box;
  template<class T> Box<T>* ptr_in_header();
  template<class T> struct Spec { int m(); };
  using H = Spec<char>;
}
";
    const MAIN: &str = "\
#include \"lookup.h\"
namespace legacy {
  template<class T> struct Box { T v; };
  using M = Box<int>;
  template<> struct Spec<int> { int g() { return 1; } };
  template<class T> struct Spec<T*> { int p() { return 2; } };
  using S = Spec<int>;
}
template<class T> int legacy::Spec<T>::m() { return 3; }
template struct legacy::Spec<double>;
";
    let sources = Sources::new(HEADER, MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let acme = fe.ast.symbols().intern("acme");
            let header_op = opening(fe, "lookup.h", "legacy");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[header_op],
                acme,
                &[],
            )
            .unwrap();
            check_split_box_template(&session, fe, HEADER, MAIN, compat);
            check_split_spec_template(&session, fe, HEADER, MAIN);
        });

        let both_moved_src = format!(
            "{}\n{}\nint main() {{ acme::Box<int> b{{1}}; acme::Spec<int> s; return b.v + s.g() == 2 ? 0 : 1; }}\n",
            HEADER.replace("namespace legacy", "namespace acme"),
            MAIN.replace("#include \"lookup.h\"\n", "")
                .replace("namespace legacy", "namespace acme")
                .replace("legacy::Spec", "acme::Spec"),
        );
        clang(&sources, compat, &both_moved_src, None);

        let split_broken_src = format!(
            "{}\n{}\n",
            HEADER.replace("namespace legacy", "namespace acme"),
            MAIN.replace("#include \"lookup.h\"\n", "").replace("legacy::Spec", "acme::Spec"),
        );
        clang(&sources, compat, &split_broken_src, Some("no template named 'Spec'"));
    }
}

fn check_segment_templates_vars_enums(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
) {
    let fts = decls_named(fe, "ft", DeclKind::FunctionTemplate);
    assert_eq!(fts.len(), 2);
    let tmpl_ret = entry_for(fe, fts[0], SplitSide::Retained);
    let tmpl_mov = entry_for(fe, fts[1], SplitSide::Moved);
    let tmpl_ret_call = ref_in_file(fe, "main.cpp", src, "return ft(1)", "return ", RefRole::Expr);
    let tmpl_mov_call = ref_in_file(fe, "main.cpp", src, "return ft(2)", "return ", RefRole::Expr);
    assert_eq!(
        session.split_ref_redeclarations(tmpl_ret_call),
        Ok(SplitRedeclarations::Opposite(vec![tmpl_mov]))
    );
    assert_eq!(
        session.split_ref_redeclarations(tmpl_mov_call),
        Ok(SplitRedeclarations::Opposite(vec![tmpl_ret]))
    );

    let vars = decls_named(fe, "var_x", DeclKind::Var);
    assert_eq!(vars.len(), 2);
    assert_eq!(
        session.split_redeclarations(vars[0]),
        Ok(SplitRedeclarations::Opposite(vec![entry_for(fe, vars[1], SplitSide::Moved)]))
    );
    assert_eq!(
        session.split_redeclarations(vars[1]),
        Ok(SplitRedeclarations::Opposite(vec![entry_for(fe, vars[0], SplitSide::Retained)]))
    );

    let enums = decls_named(fe, "Color", DeclKind::Enum);
    assert_eq!(enums.len(), 2);
    assert_eq!(
        session.split_redeclarations(enums[0]),
        Ok(SplitRedeclarations::Opposite(vec![entry_for(fe, enums[1], SplitSide::Moved)]))
    );
    assert_eq!(
        session.split_redeclarations(enums[1]),
        Ok(SplitRedeclarations::Opposite(vec![entry_for(fe, enums[0], SplitSide::Retained)]))
    );
}

fn check_segment_friends_externs_nested(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
) {
    let friends = decls_named(fe, "fr_fn", DeclKind::Function);
    assert_eq!(friends.len(), 2);
    let friend_ret = entry_for(fe, friends[0], SplitSide::Retained);
    let friend_mov = entry_for(fe, friends[1], SplitSide::Moved);
    let friend_call = ref_in_file(fe, "main.cpp", src, "+ fr_fn() + blk_fn()", "+ ", RefRole::Expr);
    assert_eq!(
        session.split_ref_redeclarations(friend_call),
        Ok(SplitRedeclarations::Opposite(vec![friend_ret]))
    );
    assert_eq!(
        session.split_redeclarations(friends[0]),
        Ok(SplitRedeclarations::Opposite(vec![friend_mov]))
    );

    let blks = decls_named(fe, "blk_fn", DeclKind::Function);
    assert_eq!(blks.len(), 2);
    let blk_ret = entry_for(fe, blks[0], SplitSide::Retained);
    let blk_mov = entry_for(fe, blks[1], SplitSide::Moved);
    let blk_ret_call =
        ref_in_file(fe, "main.cpp", src, "return blk_fn();", "return ", RefRole::Expr);
    let blk_mov_call = ref_in_file(fe, "main.cpp", src, "+ blk_fn();", "+ ", RefRole::Expr);
    assert_eq!(
        session.split_ref_redeclarations(blk_ret_call),
        Ok(SplitRedeclarations::Opposite(vec![blk_mov]))
    );
    assert_eq!(
        session.split_ref_redeclarations(blk_mov_call),
        Ok(SplitRedeclarations::Opposite(vec![blk_ret]))
    );

    let nested = decls_named(fe, "Nested", DeclKind::CXXRecord);
    assert_eq!(nested.len(), 2);
    let nested_ret = entry_for(fe, nested[0], SplitSide::Retained);
    let nested_mov = entry_for(fe, nested[1], SplitSide::Moved);
    let g_row = ref_in_file(
        fe,
        "main.cpp",
        src,
        "legacy::Outer::Nested::g()",
        "legacy::Outer::Nested::",
        RefRole::Redecl,
    );
    assert_eq!(
        respell_admissible(session, g_row, 1, NsRef::New(0), false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        session.split_ref_redeclarations(g_row),
        Ok(SplitRedeclarations::Opposite(vec![nested_ret, nested_mov]))
    );
}

#[test]
fn split_segments_friends_externs_vars_enums_and_nested_classes() {
    const SRC: &str = "\
namespace legacy {
  template<class T> int ft(T x);
  extern int var_x;
  enum class Color : int;
  struct Host { friend int fr_fn(); };
  int user_block() { extern int blk_fn(); return blk_fn(); }
  struct Outer { struct Nested; };
  int use_retained() { return ft(1) + var_x; }
  // --- CUT ---
  template<class T> int ft(T x) { return int(x); }
  int var_x = 4;
  enum class Color : int { Red = 1 };
  int fr_fn() { return 2; }
  int blk_fn() { return 3; }
  struct Outer::Nested { int g(); };
  int use_moved() { return ft(2) + var_x + fr_fn() + blk_fn(); }
}
int legacy::Outer::Nested::g() { return 5; }
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let acme = fe.ast.symbols().intern("acme");
            let op = opening(fe, "main.cpp", "legacy");
            let cut = loc_in(fe, "main.cpp", SRC, "template<class T> int ft(T x) { return", "");
            let segments = [
                OpeningWrapSegment {
                    opening: op,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: op,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let session = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[op],
                &segments,
                acme,
                &[],
            )
            .unwrap();
            check_segment_templates_vars_enums(&session, fe, SRC);
            check_segment_friends_externs_nested(&session, fe, SRC);
        });
    }
}

#[test]
fn multiple_redeclarations_per_side_and_macro_decl_spans() {
    const HEADER: &str = "\
#define DECL_M(name) int name(int x)
namespace legacy {
  DECL_M(multi);
  int multi(int x);
  int call_m() { return multi(1); }
}
";
    const MAIN: &str = "\
#include \"lookup.h\"
namespace legacy {
  int multi(int x);
  int multi(int x) { return x; }
  int call_s() { return multi(2); }
}
";
    let sources = Sources::new(HEADER, MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let acme = fe.ast.symbols().intern("acme");
            let header_op = opening(fe, "lookup.h", "legacy");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[header_op],
                acme,
                &[],
            )
            .unwrap();

            let decls = decls_named(fe, "multi", DeclKind::Function);
            assert_eq!(decls.len(), 4, "c{compat}: expected 4 decls of multi");
            let (m1, m2, s1, s2) = (decls[0], decls[1], decls[2], decls[3]);
            let m1_span = expected_span(fe, m1);
            assert!(m1_span.lo.is_file() && m1_span.hi.is_file());
            assert_eq!(span_file_name(fe, m1_span), "lookup.h");

            let m1_e = entry_for(fe, m1, SplitSide::Moved);
            let m2_e = entry_for(fe, m2, SplitSide::Moved);
            let s1_e = entry_for(fe, s1, SplitSide::Retained);
            let s2_e = entry_for(fe, s2, SplitSide::Retained);

            let call_m =
                ref_in_file(fe, "lookup.h", HEADER, "return multi(1);", "return ", RefRole::Expr);
            let call_s =
                ref_in_file(fe, "main.cpp", MAIN, "return multi(2);", "return ", RefRole::Expr);

            assert_eq!(
                session.split_ref_redeclarations(call_m),
                Ok(SplitRedeclarations::Opposite(vec![s1_e, s2_e]))
            );
            assert_eq!(
                session.split_ref_redeclarations(call_s),
                Ok(SplitRedeclarations::Opposite(vec![m1_e, m2_e]))
            );
            assert_eq!(
                session.split_redeclarations(m1),
                Ok(SplitRedeclarations::Opposite(vec![s1_e, s2_e]))
            );
            assert_eq!(
                session.split_redeclarations(s2),
                Ok(SplitRedeclarations::Opposite(vec![m1_e, m2_e]))
            );
        });
    }
}

fn check_negative_certified_and_other_refusals(
    split_session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    header: &str,
    main: &str,
) -> WrittenRefId {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let tu = NsRef::Real(ast.tu);

    let all_move_decls = decls_named(fe, "all_move", DeclKind::Function);
    assert_eq!(all_move_decls.len(), 2);
    let move_call =
        ref_in_file(fe, "main.cpp", main, "return all_move(2);", "return ", RefRole::Expr);
    assert_eq!(respell_admissible(split_session, move_call, 0, tu, false), Ok(vec![]));
    assert_eq!(
        split_session.split_ref_redeclarations(move_call),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );
    for d in all_move_decls {
        assert_eq!(
            split_session.split_redeclarations(d),
            Ok(SplitRedeclarations::Opposite(vec![]))
        );
    }

    let all_stay_decls = decls_named(fe, "all_stay", DeclKind::Function);
    assert_eq!(all_stay_decls.len(), 2);
    let stay_call =
        ref_in_file(fe, "main.cpp", main, "return all_stay(3);", "return ", RefRole::Expr);
    assert_eq!(respell_admissible(split_session, stay_call, 0, tu, false), Ok(vec![]));
    assert_eq!(
        split_session.split_ref_redeclarations(stay_call),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );
    for d in all_stay_decls {
        assert_eq!(
            split_session.split_redeclarations(d),
            Ok(SplitRedeclarations::Opposite(vec![]))
        );
    }

    let ool_row =
        ref_in_file(fe, "main.cpp", main, "legacy::ool_move(int", "legacy::", RefRole::Redecl);
    assert_eq!(respell_admissible_projected(split_session, ool_row, 1, false), Ok(vec![acme]));
    assert_eq!(
        split_session.split_ref_redeclarations(ool_row),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );

    let glued_row = ref_in_file(
        fe,
        "main.cpp",
        main,
        "GlueRet legacy::glue_fn()",
        "GlueRet legacy::",
        RefRole::Redecl,
    );
    let acme_ns = split_session.projected_ref_owner(glued_row).unwrap();
    assert_eq!(
        respell_admissible(split_session, glued_row, 1, acme_ns, true),
        Err(R::QualifierGlues)
    );
    assert_eq!(
        split_session.split_ref_redeclarations(glued_row),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );

    let local_row = ref_in_file(fe, "lookup.h", header, "return local +", "return ", RefRole::Expr);
    assert_eq!(
        requal_admissible(split_session, local_row, acme_ns, true),
        Err(R::NotNamespaceMember)
    );
    assert_eq!(
        split_session.split_ref_redeclarations(local_row),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );

    let dep_row = ref_in_file(fe, "main.cpp", main, "return f_dep(t);", "return ", RefRole::Expr);
    assert_eq!(
        split_session.split_ref_redeclarations(dep_row),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );

    check_split_overload_refs(split_session, fe, main, acme);

    let udir_row = ref_in_file(
        fe,
        "main.cpp",
        main,
        "using namespace legacy;",
        "using namespace ",
        RefRole::UsingDirective,
    );
    assert_eq!(
        split_session.split_ref_redeclarations(udir_row),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );
    move_call
}

fn check_split_overload_refs(
    split_session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    main: &str,
    acme: kiln_source::symbol::Symbol,
) {
    let ov_call =
        ref_in_file(fe, "main.cpp", main, "legacy::split_ov(1)", "legacy::", RefRole::Expr);
    assert_eq!(respell_admissible_projected(split_session, ov_call, 1, false), Ok(vec![acme]));
    assert_eq!(
        split_session.split_ref_redeclarations(ov_call),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );

    let ov_addr =
        ref_in_file(fe, "main.cpp", main, "&legacy::split_ov;", "&legacy::", RefRole::Expr);
    assert_eq!(
        respell_admissible_projected(split_session, ov_addr, 1, false),
        Err(R::QualifierUnstable)
    );
    assert_eq!(
        split_session.split_ref_redeclarations(ov_addr),
        Ok(SplitRedeclarations::Opposite(vec![]))
    );
}

fn check_non_split_not_applicable(fe: &FrontEnd<'_, '_>, hdr_op: DeclId, move_call: WrittenRefId) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let all_move_first = decls_named(fe, "all_move", DeclKind::Function)[0];

    let plain = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    assert_eq!(plain.split_ref_redeclarations(move_call), Ok(SplitRedeclarations::NotApplicable));
    assert_eq!(plain.split_redeclarations(all_move_first), Ok(SplitRedeclarations::NotApplicable));
    assert_eq!(SplitRedeclarations::NotApplicable.as_slice(), None);

    let legacy_primary = ast.primary_context(hdr_op);
    let acme_path = [acme];
    let rename_cf = NsCounterfactual {
        new_ns: &[NewNs { parent: NsRef::Real(ast.tu), name: acme, inline: false }],
        rename_ns: &[(legacy_primary, &acme_path)],
        ..Default::default()
    };
    let renamed = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &rename_cf);
    assert_eq!(renamed.split_ref_redeclarations(move_call), Ok(SplitRedeclarations::NotApplicable));
    assert_eq!(
        renamed.split_redeclarations(all_move_first),
        Ok(SplitRedeclarations::NotApplicable)
    );

    let placements = RequalSession::with_placements(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &NsCounterfactual::NONE,
        &[],
    )
    .unwrap();
    assert_eq!(
        placements.split_ref_redeclarations(move_call),
        Ok(SplitRedeclarations::NotApplicable)
    );
    assert_eq!(
        placements.split_redeclarations(all_move_first),
        Ok(SplitRedeclarations::NotApplicable)
    );

    let plain_lookup = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
    assert_eq!(
        plain_lookup.split_redeclarations(all_move_first),
        Ok(SplitRedeclarations::NotApplicable)
    );

    let direct_split = NamespaceLookupAt::with_split_segments(
        ast,
        fe.sm,
        &[SplitSegment { opening: hdr_op, start: None, end: None, side: SplitSide::Moved }],
        acme,
        &[],
    )
    .unwrap();
    let stay_decls = decls_named(fe, "all_stay", DeclKind::Function);
    assert_eq!(
        direct_split.split_redeclarations(stay_decls[0]),
        Ok(SplitRedeclarations::Opposite(vec![entry_for(fe, stay_decls[1], SplitSide::Retained)]))
    );
}

#[test]
fn negative_cases_all_moving_all_staying_non_split_and_other_refusals() {
    const HEADER: &str = "\
struct GlueRet { int v; };
namespace legacy {
  int all_move(int x);
  int all_stay(int x);
  int ool_move(int x);
  ::GlueRet glue_fn();
  int split_ov(int x);
  int local_demo(int param) {
    int local = param;
    return local + all_move(1);
  }
}
";
    const MAIN: &str = "\
#include \"lookup.h\"
namespace legacy {
  int all_move(int x) { return x + 1; }
  int use_all_move() { return all_move(2); }
}
namespace legacy {
  int all_stay(int x) { return x + 2; }
  int split_ov(double x) { return int(x); }
  int use_all_stay() { return all_stay(3); }
}
int legacy::ool_move(int x) { return x + 3; }
GlueRet legacy::glue_fn() { return {1}; }
int call_ov() { return legacy::split_ov(1); }
int (*ov_ptr)(int) = &legacy::split_ov;
template<class T> int dep_call(T t) { return f_dep(t); }
using namespace legacy;
";
    let sources = Sources::new(HEADER, MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let hdr_op = opening(fe, "lookup.h", "legacy");
            let main_ops: Vec<_> = ast
                .namespace_defs()
                .filter(|d| {
                    fe.sm.offset_of(d.namespace_kw).is_some_and(|(id, _)| {
                        Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == "main.cpp")
                    }) && ast.decls.lexical_ctx(d.decl) == Some(ast.tu)
                })
                .map(|d| d.decl)
                .collect();
            assert_eq!(main_ops.len(), 2);

            let cut1 = loc_in(fe, "lookup.h", HEADER, "int all_stay(int x);", "");
            let cut2 = loc_in(fe, "lookup.h", HEADER, "int ool_move(int x);", "");
            let split_session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[hdr_op, main_ops[0]],
                &[
                    OpeningWrapSegment {
                        opening: hdr_op,
                        start: None,
                        end: Some(cut1),
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: hdr_op,
                        start: Some(cut1),
                        end: Some(cut2),
                        side: SplitSide::Retained,
                    },
                    OpeningWrapSegment {
                        opening: hdr_op,
                        start: Some(cut2),
                        end: None,
                        side: SplitSide::Moved,
                    },
                    OpeningWrapSegment {
                        opening: main_ops[0],
                        start: None,
                        end: None,
                        side: SplitSide::Moved,
                    },
                ],
                acme,
                &[],
            )
            .unwrap();
            let move_call =
                check_negative_certified_and_other_refusals(&split_session, fe, HEADER, MAIN);
            check_non_split_not_applicable(fe, hdr_op, move_call);
        });
    }
}

fn check_nested_using_and_ool(fe: &FrontEnd<'_, '_>, header: &str, main: &str, compat: &str) {
    let acme = fe.ast.symbols().intern("acme");
    let header_op = opening(fe, "lookup.h", "legacy");
    let session = RequalSession::with_retained_openings(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[header_op],
        acme,
        &[],
    )
    .unwrap();

    let decls = decls_named(fe, "nested_f", DeclKind::Function);
    assert_eq!(decls.len(), 3, "c{compat}: hdr decl, main decl, TU out-of-line def");
    let (d_hdr, d_main, d_tu) = (decls[0], decls[1], decls[2]);
    let hdr_entry = entry_for(fe, d_hdr, SplitSide::Moved);
    let main_entry = entry_for(fe, d_main, SplitSide::Retained);

    let using_m = ref_in_file(
        fe,
        "lookup.h",
        header,
        "using detail::nested_f;",
        "using detail::",
        RefRole::UsingDecl,
    );
    let using_s = ref_in_file(
        fe,
        "main.cpp",
        main,
        "using detail::nested_f;",
        "using detail::",
        RefRole::UsingDecl,
    );
    let using_other = ref_in_file(
        fe,
        "main.cpp",
        main,
        "using legacy::detail::nested_f;",
        "using legacy::detail::",
        RefRole::UsingDecl,
    );
    let ool_row = ref_in_file(
        fe,
        "main.cpp",
        main,
        "legacy::detail::nested_f(int",
        "legacy::detail::",
        RefRole::Redecl,
    );
    let nns_legacy =
        ref_in_file(fe, "main.cpp", main, "legacy::detail::nested_f(1)", "", RefRole::Nns);
    let nns_detail =
        ref_in_file(fe, "main.cpp", main, "legacy::detail::nested_f(1)", "legacy::", RefRole::Nns);

    assert_eq!(
        session.split_ref_redeclarations(using_m),
        Ok(SplitRedeclarations::Opposite(vec![main_entry]))
    );
    assert_eq!(
        session.split_ref_redeclarations(using_s),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry]))
    );
    for row in [using_other, ool_row, nns_legacy, nns_detail] {
        assert_eq!(
            session.split_ref_redeclarations(row),
            Ok(SplitRedeclarations::Opposite(vec![hdr_entry, main_entry]))
        );
    }
    assert_eq!(
        session.split_redeclarations(d_tu),
        Ok(SplitRedeclarations::Opposite(vec![hdr_entry, main_entry]))
    );
}

#[test]
fn split_nested_namespace_using_decl_and_out_of_line_def() {
    const HEADER: &str = "\
namespace legacy {
  namespace detail {
    int nested_f(int x);
  }
  namespace inner_m {
    using detail::nested_f;
  }
}
";
    const MAIN: &str = "\
#include \"lookup.h\"
namespace legacy {
  namespace detail {
    int nested_f(int x);
  }
  namespace inner_s {
    using detail::nested_f;
  }
}
namespace other {
  using legacy::detail::nested_f;
}
int legacy::detail::nested_f(int x) { return x + 7; }
int call_nested() { return legacy::detail::nested_f(1); }
";
    let sources = Sources::new(HEADER, MAIN);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| check_nested_using_and_ool(fe, HEADER, MAIN, compat));
    }
}
