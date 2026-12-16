//! Declarative ownership and out-of-line declarators for moved namespaces in
//! split sessions (WP-5177).

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    DeclarativeOwnership, DeclarativeSpelling, SplitSegment, is_split_instantiation_backing,
    split_decl_file_spans,
};
use kiln_ast::templates::SpecKind;
use kiln_driver::{
    AddedUsingDirective, MemberDeclaratorForm, OpeningWrapSegment, SplitSide, requal_admissible,
    respell_admissible, respell_admissible_projected, respell_member_declarator_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Loc;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};
use RequalReason as R;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    let offset = u32::try_from(source.find(needle).unwrap()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn at_with_prefix(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, prefix: &str) -> Loc {
    let offset = u32::try_from(source.find(needle).unwrap() + prefix.len()).unwrap();
    fe.sm.loc(fe.main_file.unwrap(), offset)
}

fn ref_at(fe: &FrontEnd<'_, '_>, loc: Loc, role: RefRole) -> WrittenRefId {
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == role && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row at {loc:?}"))
}

fn ref_in(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    needle: &str,
    prefix: &str,
    role: RefRole,
) -> WrittenRefId {
    ref_at(fe, at_with_prefix(fe, source, needle, prefix), role)
}

fn cut_session<'a>(
    fe: &'a FrontEnd<'a, '_>,
    source: &str,
    cut_before: &str,
    first_side: SplitSide,
    second_side: SplitSide,
    added: &[AddedUsingDirective<'_>],
) -> RequalSession<'a, 'static> {
    let ast = fe.ast;
    let op = opening(fe, "main.cpp", "legacy");
    let cut = at(fe, source, cut_before);
    let segments = [
        OpeningWrapSegment { opening: op, start: None, end: Some(cut), side: first_side },
        OpeningWrapSegment { opening: op, start: Some(cut), end: None, side: second_side },
    ];
    RequalSession::with_split_segments(
        ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &[op],
        &segments,
        ast.symbols().intern("acme"),
        added,
    )
    .unwrap_or_else(|e| panic!("split session failed: {e:?}"))
}

fn legacy_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let legacy = fe.ast.symbols().intern("legacy");
    fe.ast
        .namespace_defs()
        .filter(|d| {
            fe.ast.decls.lexical_ctx(d.decl) == Some(fe.ast.tu)
                && fe.ast.decls.get(d.decl).name().as_ident() == Some(legacy)
        })
        .map(|d| d.decl)
        .collect()
}

fn find_decl(fe: &FrontEnd<'_, '_>, name: &str, kind: DeclKind) -> DeclId {
    let sym = fe.ast.symbols().intern(name);
    fe.ast
        .decls
        .ids()
        .find(|&d| {
            let decl = fe.ast.decls.get(d);
            decl.kind() == kind && decl.name().as_ident() == Some(sym)
        })
        .unwrap_or_else(|| panic!("missing {kind:?} {name}"))
}

fn check_moving_class_template_general(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    compat: &str,
    out_owner: NsRef,
) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let tu = NsRef::Real(ast.tu);

    // In-segment unqualified out-of-class definitions, specs, and instantiation certify as written.
    for (needle, prefix, role) in [
        ("InSeg<T>::h = 10;", "InSeg<T>::", RefRole::Redecl),
        ("InSeg<T>::f()", "InSeg<T>::", RefRole::Redecl),
        ("InSeg<T>::I { static", "InSeg<T>::", RefRole::Redecl),
        ("InSeg<T>::I::k = 20;", "InSeg<T>::I::", RefRole::Redecl),
        ("InSeg<int>", "", RefRole::SpecTarget),
        ("InSeg<T*>", "", RefRole::SpecTarget),
        ("InSeg<char>;", "", RefRole::SpecTarget),
    ] {
        let id = ref_in(fe, src, needle, prefix, role);
        assert_eq!(
            respell_admissible(session, id, 0, tu, false),
            Ok(vec![]),
            "c{compat}: as-written {needle}"
        );
    }
    let inseg_f = ref_in(fe, src, "InSeg<T>::f()", "InSeg<T>::", RefRole::Redecl);
    let edit = respell_member_declarator_admissible(session, inseg_f, 0, tu, Unrooted).unwrap();
    assert!(edit.namespace_prefix.is_empty());

    // Global-scope qualified out-of-class definitions, specs, and instantiation certify with `acme`.
    for (needle, prefix, role, rooted_ok) in [
        ("legacy::Out<T>::h = 11;", "legacy::Out<T>::", RefRole::Redecl, true),
        ("legacy::Out<T>::f()", "legacy::Out<T>::", RefRole::Redecl, true),
        ("legacy::Out<T>::I { static", "legacy::Out<T>::", RefRole::Redecl, false),
        ("legacy::Out<T>::I::k = 21;", "legacy::Out<T>::I::", RefRole::Redecl, true),
        ("legacy::Out<int>", "legacy::", RefRole::SpecTarget, false),
        ("legacy::Out<T*>", "legacy::", RefRole::SpecTarget, false),
        ("legacy::Out<char>;", "legacy::", RefRole::SpecTarget, true),
    ] {
        let id = ref_in(fe, src, needle, prefix, role);
        assert_eq!(
            respell_admissible(session, id, 0, tu, false),
            Err(R::QualifierUnstable),
            "c{compat}: stale {needle}"
        );
        assert_eq!(
            respell_admissible(session, id, 1, out_owner, false),
            Ok(vec![acme]),
            "c{compat}: unrooted {needle}"
        );
        let rooted = respell_admissible(session, id, 1, out_owner, true);
        if rooted_ok {
            assert_eq!(rooted, Ok(vec![acme]), "c{compat}: rooted {needle}");
        } else {
            assert_eq!(rooted, Err(R::GccPortability), "c{compat}: rooted {needle}");
        }
        if role == RefRole::SpecTarget {
            assert_eq!(
                respell_admissible_projected(session, id, 1, false),
                Ok(vec![acme]),
                "c{compat}: projected {needle}"
            );
        }
    }
}

fn check_moving_class_template_declarators(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    compat: &str,
    out_owner: NsRef,
) {
    let acme = fe.ast.symbols().intern("acme");
    let out_h = ref_in(fe, src, "legacy::Out<T>::h = 11;", "legacy::Out<T>::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted] {
        let edit = respell_member_declarator_admissible(session, out_h, 1, out_owner, form)
            .unwrap_or_else(|e| panic!("c{compat} Out::h {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme]);
    }
    assert_eq!(
        respell_member_declarator_admissible(session, out_h, 1, out_owner, TrailingReturn),
        Err(R::TrailingReturnForm)
    );

    let ok_ret = ref_in(fe, src, "legacy::Out<T>::ok_ret()", "legacy::Out<T>::", RefRole::Redecl);
    assert_eq!(respell_admissible(session, ok_ret, 1, out_owner, true), Err(R::QualifierGlues));
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_member_declarator_admissible(session, ok_ret, 1, out_owner, form)
            .unwrap_or_else(|e| panic!("c{compat} ok_ret {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme]);
        assert_eq!(edit.trailing_return.is_some(), form == TrailingReturn);
    }

    let bad_ret = ref_in(fe, src, "legacy::Out<T>::bad_ret()", "legacy::Out<T>::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted] {
        let edit = respell_member_declarator_admissible(session, bad_ret, 1, out_owner, form)
            .unwrap_or_else(|e| panic!("c{compat} bad_ret {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme]);
    }
    assert_eq!(
        respell_member_declarator_admissible(session, bad_ret, 1, out_owner, TrailingReturn),
        Err(R::TrailingReturnLookup)
    );
}

#[test]
fn moving_class_template_members_specs_and_instantiations_certify() {
    const SRC: &str = "\
struct GlobalRet { int v = 3; };
struct Shadowed { int v = 1; };
namespace legacy {
  int keep = 1;
  struct Shadowed { double d = 2.0; };
  template<class T> struct InSeg {
    static int h;
    int f();
    struct I;
  };
  template<class T> int InSeg<T>::h = 10;
  template<class T> int InSeg<T>::f() { return h; }
  template<class T> struct InSeg<T>::I { static int k; };
  template<class T> int InSeg<T>::I::k = 20;
  template<> struct InSeg<int> { int g() { return 30; } };
  template<class T> struct InSeg<T*> { int p() { return 40; } };
  template struct InSeg<char>;

  template<class T> struct Out {
    static int h;
    int f();
    struct I;
    ::GlobalRet ok_ret();
    ::Shadowed bad_ret();
  };
}
template<class T> int legacy::Out<T>::h = 11;
template<class T> int legacy::Out<T>::f() { return h; }
template<class T> struct legacy::Out<T>::I { static int k; };
template<class T> int legacy::Out<T>::I::k = 21;
template<class T> GlobalRet legacy::Out<T>::ok_ret() { return {}; }
template<class T> Shadowed legacy::Out<T>::bad_ret() { return {}; }
template<> struct legacy::Out<int> { int g() { return 31; } };
template<class T> struct legacy::Out<T*> { int p() { return 41; } };
template struct legacy::Out<char>;
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let session = cut_session(
                fe,
                SRC,
                "struct Shadowed { double",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let out_owner =
                session.projected_owner(find_decl(fe, "Out", DeclKind::ClassTemplate)).unwrap();
            assert!(matches!(out_owner, NsRef::New(_)), "c{compat}: {out_owner:?}");
            check_moving_class_template_general(&session, fe, SRC, compat, out_owner);
            check_moving_class_template_declarators(&session, fe, SRC, compat, out_owner);
        });

        let edited = SRC
            .replace(
                "  struct Shadowed { double",
                "}\nnamespace acme {\n  struct Shadowed { double",
            )
            .replace("legacy::Out", "acme::Out")
            .replace("template struct acme::Out<char>;", "template struct ::acme::Out<char>;")
            .replace(
                "template<class T> GlobalRet acme::Out<T>::ok_ret() { return {}; }",
                "template<class T> auto ::acme::Out<T>::ok_ret() -> GlobalRet { return {}; }",
            )
            .replace(
                "template<class T> Shadowed acme::Out<T>::bad_ret() { return {}; }",
                "template<class T> Shadowed (::acme::Out<T>::bad_ret)() { return {}; }",
            )
            + "\nint main() {\n\
               acme::InSeg<char> a; acme::InSeg<int> ai; acme::InSeg<int*> ap;\n\
               acme::Out<char> b; acme::Out<int> bi; acme::Out<int*> bp;\n\
               int sum = legacy::keep + a.f() + acme::InSeg<char>::I::k + ai.g() + ap.p()\n\
                 + b.f() + acme::Out<char>::I::k + bi.g() + bp.p() + b.ok_ret().v + b.bad_ret().v;\n\
               return sum == (1 + 10 + 20 + 30 + 40 + 11 + 21 + 31 + 41 + 3 + 1) ? 0 : 1;\n\
             }\n";
        clang(&sources, compat, &edited, None);
        // Trailing-return rewrite of `bad_ret` rebinds `Shadowed` to `acme::Shadowed`, which Clang rejects.
        let bad_trailing = edited.replace(
            "template<class T> Shadowed (::acme::Out<T>::bad_ret)() { return {}; }",
            "template<class T> auto ::acme::Out<T>::bad_ret() -> Shadowed { return {}; }",
        );
        clang(&sources, compat, &bad_trailing, Some("out-of-line definition"));
    }
}

fn check_moving_fn_var_templates_general(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    compat: &str,
    sub_owner: NsRef,
    acme_root: NsRef,
) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let sub = ast.symbols().intern("sub");
    let tu = NsRef::Real(ast.tu);

    // Unqualified explicit spec & explicit inst inside the moved segment certify as written.
    for needle in ["in_ft<int>", "in_ft<long>"] {
        let id = ref_in(fe, src, needle, "", RefRole::SpecTarget);
        assert_eq!(
            respell_admissible(session, id, 0, tu, false),
            Ok(vec![]),
            "c{compat}: as-written {needle}"
        );
    }

    // Global-scope function template & variable template definitions, specs, and instantiations:
    // check BOTH full replacement (replaced=2, target=acme::sub) AND partial prefix (replaced=1, target=acme).
    for (needle, role) in [
        ("legacy::sub::ft(T x)", RefRole::Redecl),
        ("legacy::sub::ft<int>(int x)", RefRole::SpecTarget),
        ("legacy::sub::ft<long>(long);", RefRole::SpecTarget),
        ("legacy::sub::vt = 3;", RefRole::Redecl),
        ("legacy::sub::vt<T*> = 4;", RefRole::SpecTarget),
        ("legacy::sub::vt<int> = 5;", RefRole::SpecTarget),
        ("legacy::sub::vt<long>;", RefRole::SpecTarget),
    ] {
        let id = ref_in(fe, src, needle, "legacy::sub::", role);
        assert_eq!(
            respell_admissible(session, id, 0, tu, false),
            Err(R::QualifierUnstable),
            "c{compat}: stale {needle}"
        );
        assert_eq!(
            respell_admissible(session, id, 2, sub_owner, false),
            Ok(vec![acme, sub]),
            "c{compat}: full unrooted {needle}"
        );
        assert_eq!(
            respell_admissible(session, id, 2, sub_owner, true),
            Ok(vec![acme, sub]),
            "c{compat}: full rooted {needle}"
        );
        assert_eq!(
            respell_admissible(session, id, 1, acme_root, false),
            Ok(vec![acme]),
            "c{compat}: partial prefix unrooted {needle}"
        );
        assert_eq!(
            respell_admissible(session, id, 1, acme_root, true),
            Ok(vec![acme]),
            "c{compat}: partial prefix rooted {needle}"
        );
        assert_eq!(
            respell_admissible_projected(session, id, 2, true),
            Ok(vec![acme, sub]),
            "c{compat}: projected {needle}"
        );
    }
}

fn check_moving_fn_var_declarators(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    compat: &str,
    sub_owner: NsRef,
    acme_root: NsRef,
) {
    let acme = fe.ast.symbols().intern("acme");
    let sub = fe.ast.symbols().intern("sub");

    let ok_fn = ref_in(fe, src, "legacy::sub::ok_fn()", "legacy::sub::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit = respell_namespace_declarator_admissible(session, ok_fn, 2, sub_owner, form)
            .unwrap_or_else(|e| panic!("c{compat} ok_fn {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme, sub]);
        assert_eq!(edit.trailing_return.is_some(), form == TrailingReturn);
    }
    let bad_fn = ref_in(fe, src, "legacy::sub::bad_fn()", "legacy::sub::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted] {
        let edit = respell_namespace_declarator_admissible(session, bad_fn, 2, sub_owner, form)
            .unwrap_or_else(|e| panic!("c{compat} bad_fn {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme, sub]);
    }
    assert_eq!(
        respell_namespace_declarator_admissible(session, bad_fn, 2, sub_owner, TrailingReturn),
        Err(R::TrailingReturnLookup)
    );

    let var_def = ref_in(fe, src, "legacy::sub::var_def = 7;", "legacy::sub::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted] {
        let edit = respell_namespace_declarator_admissible(session, var_def, 1, acme_root, form)
            .unwrap_or_else(|e| panic!("c{compat} var_def {form:?}: {e:?}"));
        assert_eq!(edit.namespace_prefix, vec![acme]);
    }
    assert_eq!(
        respell_namespace_declarator_admissible(session, var_def, 1, acme_root, TrailingReturn),
        Err(R::TrailingReturnForm)
    );
}

#[test]
fn moving_function_and_variable_templates_certify() {
    const SRC: &str = "\
struct GlobalRet { int v = 5; };
struct Shadowed { int v = 2; };
namespace legacy {
  int keep = 1;
  struct Shadowed { double d = 9.0; };
  template<class T> int in_ft(T x) { return int(x); }
  template<> int in_ft<int>(int x) { return x + 1; }
  template int in_ft<long>(long);

  namespace sub {
    template<class T> int ft(T);
    template<class T> extern int vt;
    ::GlobalRet ok_fn();
    ::Shadowed bad_fn();
    extern int var_def;
  }
}
template<class T> int legacy::sub::ft(T x) { return int(x) + 2; }
template<> int legacy::sub::ft<int>(int x) { return x + 10; }
template int legacy::sub::ft<long>(long);
template<class T> int legacy::sub::vt = 3;
template<class T> int legacy::sub::vt<T*> = 4;
template<> int legacy::sub::vt<int> = 5;
template int legacy::sub::vt<long>;
GlobalRet legacy::sub::ok_fn() { return {}; }
Shadowed legacy::sub::bad_fn() { return {}; }
int legacy::sub::var_def = 7;
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let session = cut_session(
                fe,
                SRC,
                "struct Shadowed { double",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let sub_owner =
                session.projected_owner(find_decl(fe, "ft", DeclKind::FunctionTemplate)).unwrap();
            let acme_root = session.projected_namespace(sub_owner).unwrap().parent.unwrap();
            assert!(matches!(sub_owner, NsRef::New(_)));
            assert!(matches!(acme_root, NsRef::New(_)));
            check_moving_fn_var_templates_general(&session, fe, SRC, compat, sub_owner, acme_root);
            check_moving_fn_var_declarators(&session, fe, SRC, compat, sub_owner, acme_root);
        });

        let edited = SRC
            .replace(
                "  struct Shadowed { double",
                "}\nnamespace acme {\n  struct Shadowed { double",
            )
            .replace("legacy::sub::", "acme::sub::")
            .replace(
                "GlobalRet acme::sub::ok_fn() { return {}; }",
                "auto ::acme::sub::ok_fn() -> GlobalRet { return {}; }",
            )
            .replace(
                "Shadowed acme::sub::bad_fn() { return {}; }",
                "Shadowed (::acme::sub::bad_fn)() { return {}; }",
            )
            + "\nint main() {\n\
               int sum = legacy::keep + acme::in_ft<int>(1) + acme::in_ft<long>(2)\n\
                 + acme::sub::ft<int>(1) + acme::sub::ft<long>(2)\n\
                 + acme::sub::vt<char> + acme::sub::vt<int*> + acme::sub::vt<int> + acme::sub::vt<long>\n\
                 + acme::sub::ok_fn().v + acme::sub::bad_fn().v + acme::sub::var_def;\n\
               return sum == (1 + 2 + 2 + 11 + 4 + 3 + 4 + 5 + 3 + 5 + 2 + 7) ? 0 : 1;\n\
             }\n";
        clang(&sources, compat, &edited, None);
    }
}

fn check_moving_tag_definitions(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    out_owner: NsRef,
    inl_owner: NsRef,
) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let v1 = ast.symbols().intern("v1");
    let tu = NsRef::Real(ast.tu);

    for (needle, prefix, replaced, target, expected) in [
        ("legacy::Fwd {", "legacy::", 1, out_owner, vec![acme]),
        ("legacy::E : int", "legacy::", 1, out_owner, vec![acme]),
        ("legacy::v1::InlTag {", "legacy::v1::", 2, inl_owner, vec![acme, v1]),
    ] {
        let id = ref_in(fe, src, needle, prefix, RefRole::Redecl);
        assert_eq!(respell_admissible(session, id, 0, tu, false), Err(R::QualifierUnstable));
        assert_eq!(respell_admissible(session, id, replaced, target, false), Ok(expected));
        assert_eq!(respell_admissible(session, id, replaced, target, true), Err(R::GccPortability));
    }
    // Preserves direct-vs-inline attachment: `legacy::v1::InlTag` cannot drop `v1`,
    // and `legacy::InlTagOuter` (defined via outer namespace) stays refused as in a plain session.
    let inl_tag = ref_in(fe, src, "legacy::v1::InlTag {", "legacy::v1::", RefRole::Redecl);
    assert_eq!(
        respell_admissible(session, inl_tag, 2, out_owner, false),
        Err(R::QualifierUnstable)
    );
    let inl_outer = ref_in(fe, src, "legacy::InlTagOuter {", "legacy::", RefRole::Redecl);
    assert_eq!(
        respell_admissible(session, inl_outer, 1, out_owner, false),
        Err(R::QualifierUnstable)
    );
}

fn check_moving_non_template_class_members(
    session: &RequalSession<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    out_owner: NsRef,
) {
    let ast = fe.ast;
    let acme = ast.symbols().intern("acme");
    let tu = NsRef::Real(ast.tu);

    for (needle, prefix) in [
        ("InClass::m()", "InClass::"),
        ("InClass::s = 4;", "InClass::"),
        ("InClass::Nested {", "InClass::"),
    ] {
        let id = ref_in(fe, src, needle, prefix, RefRole::Redecl);
        assert_eq!(respell_admissible(session, id, 0, tu, false), Ok(vec![]), "{needle}");
    }

    let out_m = ref_in(fe, src, "legacy::OutClass::m()", "legacy::OutClass::", RefRole::Redecl);
    assert_eq!(respell_admissible(session, out_m, 0, tu, false), Err(R::QualifierUnstable));
    assert_eq!(respell_admissible(session, out_m, 1, out_owner, false), Ok(vec![acme]));
    assert_eq!(respell_admissible(session, out_m, 1, out_owner, true), Ok(vec![acme]));
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        let edit =
            respell_member_declarator_admissible(session, out_m, 1, out_owner, form).unwrap();
        assert_eq!(edit.namespace_prefix, vec![acme]);
    }

    let out_nested =
        ref_in(fe, src, "legacy::OutClass::Nested {", "legacy::OutClass::", RefRole::Redecl);
    assert_eq!(respell_admissible(session, out_nested, 1, out_owner, false), Ok(vec![acme]));
    assert_eq!(respell_admissible(session, out_nested, 1, out_owner, true), Err(R::GccPortability));
}

#[test]
fn moving_non_template_class_members_and_tag_definitions_certify() {
    const SRC: &str = "\
namespace legacy { int keep = 1; }
namespace legacy {
  struct InClass {
    int m();
    static int s;
    struct Nested;
  };
  int InClass::m() { return s; }
  int InClass::s = 4;
  struct InClass::Nested { int v = 5; };

  struct OutClass {
    int m();
    static int s;
    struct Nested;
  };
  struct Fwd;
  enum class E : int;
  inline namespace v1 { struct InlTag; struct InlTagOuter; }
}
int legacy::OutClass::m() { return s; }
int legacy::OutClass::s = 6;
struct legacy::OutClass::Nested { int v = 7; };
struct legacy::Fwd { int v = 8; };
enum class legacy::E : int { a = 9 };
struct legacy::v1::InlTag { int v = 10; };
struct legacy::InlTagOuter { int v = 11; };
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let roots = legacy_openings(fe);
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[roots[1]],
                acme,
                &[],
            )
            .unwrap();
            let out_owner =
                session.projected_owner(find_decl(fe, "OutClass", DeclKind::CXXRecord)).unwrap();
            let inl_owner =
                session.projected_owner(find_decl(fe, "InlTag", DeclKind::CXXRecord)).unwrap();
            assert!(matches!(out_owner, NsRef::New(_)) && matches!(inl_owner, NsRef::New(_)));
            assert_ne!(out_owner, inl_owner);
            check_moving_non_template_class_members(&session, fe, SRC, out_owner);
            check_moving_tag_definitions(&session, fe, SRC, out_owner, inl_owner);
        });

        let second_ns = SRC.rfind("namespace legacy {").unwrap();
        let edited = format!(
            "{}{}",
            &SRC[..second_ns],
            SRC[second_ns..]
                .replacen("namespace legacy {", "namespace acme {", 1)
                .replace("legacy::OutClass", "acme::OutClass")
                .replace("legacy::Fwd", "acme::Fwd")
                .replace("legacy::E", "acme::E")
                .replace("legacy::v1::InlTag", "acme::v1::InlTag")
                .replace("legacy::InlTagOuter", "acme::InlTagOuter")
        ) + "\nint main() {\n\
           acme::InClass a; acme::InClass::Nested an;\n\
           acme::OutClass b; acme::OutClass::Nested bn;\n\
           acme::Fwd f; acme::InlTag t;\n\
           int sum = legacy::keep + a.m() + an.v + b.m() + bn.v + f.v + int(acme::E::a) + t.v;\n\
           return sum == (1 + 4 + 5 + 6 + 7 + 8 + 9 + 10) ? 0 : 1;\n\
         }\n";
        clang(&sources, compat, &edited, None);
    }
}

fn check_staying_entities(fe: &FrontEnd<'_, '_>, src: &str, compat: &str, with_using: bool) {
    let ast = fe.ast;
    let legacy = ast.symbols().intern("legacy");
    let tu = NsRef::Real(ast.tu);
    let cut_loc = at(fe, src, "int moved_pad = 1;");
    let legacy_path = [legacy];
    let added = if with_using {
        vec![AddedUsingDirective {
            at: cut_loc,
            written: &legacy_path,
            rooted: true,
            target: &legacy_path,
            guard: false,
            at_boundary: Some(kiln_driver::BoundarySide::StartsSegment),
        }]
    } else {
        vec![]
    };
    let session =
        cut_session(fe, src, "int moved_pad = 1;", SplitSide::Retained, SplitSide::Moved, &added);
    let acme_ns = session.projected_owner(find_decl(fe, "moved_pad", DeclKind::Var)).unwrap();
    assert!(matches!(acme_ns, NsRef::New(_)));

    // Every staying template / function / tag MUST refuse certifying `acme` (NsRef::New)!
    for (needle, prefix, role) in [
        ("legacy::Stay<int>", "legacy::", RefRole::SpecTarget),
        ("legacy::Stay<char>;", "legacy::", RefRole::SpecTarget),
        ("legacy::stay_ft<int>", "legacy::", RefRole::SpecTarget),
        ("legacy::stay_ft<long>", "legacy::", RefRole::SpecTarget),
        ("legacy::stay_fn()", "legacy::", RefRole::Redecl),
        ("legacy::StayTag {", "legacy::", RefRole::Redecl),
    ] {
        let id = ref_in(fe, src, needle, prefix, role);
        assert_eq!(
            respell_admissible(&session, id, 0, tu, false),
            Ok(vec![]),
            "c{compat} using={with_using}: staying as-written {needle}"
        );
        assert_eq!(
            respell_admissible(&session, id, 1, acme_ns, false),
            Err(R::QualifierUnstable),
            "c{compat} using={with_using}: staying MUST refuse acme for {needle}"
        );
    }

    if !with_using {
        let stay_f = ref_in(fe, src, "legacy::Stay<T>::f()", "legacy::Stay<T>::", RefRole::Redecl);
        assert_eq!(
            respell_admissible(&session, stay_f, 1, acme_ns, false),
            Err(R::QualifierUnstable)
        );
        assert_eq!(
            respell_member_declarator_admissible(&session, stay_f, 1, acme_ns, Unrooted),
            Err(R::QualifierUnstable)
        );
    }
    let stay_fn = ref_in(fe, src, "legacy::stay_fn()", "legacy::", RefRole::Redecl);
    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
        assert_eq!(
            respell_namespace_declarator_admissible(&session, stay_fn, 1, acme_ns, form),
            Err(R::QualifierUnstable),
            "c{compat} using={with_using}: staying fn {form:?}"
        );
    }
}

#[test]
fn staying_entities_refuse_moved_namespace_even_with_using_directive() {
    const SRC: &str = "\
namespace legacy {
  template<class T> struct Stay { int f(); static int h; };
  template<class T> int stay_ft(T x) { return int(x); }
  int stay_fn();
  struct StayTag;
  int moved_pad = 1;
}
template<class T> int legacy::Stay<T>::f() { return h; }
template<class T> int legacy::Stay<T>::h = 2;
template<> struct legacy::Stay<int> { int g() { return 3; } };
template struct legacy::Stay<char>;
template<> int legacy::stay_ft<int>(int x) { return x + 4; }
template int legacy::stay_ft<long>(long);
int legacy::stay_fn() { return 5; }
struct legacy::StayTag { int v = 6; };
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        for with_using in [false, true] {
            sources.check(compat, |fe| check_staying_entities(fe, SRC, compat, with_using));
        }

        let base = SRC.replace(
            "  int moved_pad = 1;",
            "}\nnamespace acme {\n  using namespace ::legacy;\n  int moved_pad = 1;",
        ) + "\nint main() { return 0; }\n";
        let no_using = SRC
            .replace("  int moved_pad = 1;", "}\nnamespace acme {\n  int moved_pad = 1;")
            + "\nint main() { return 0; }\n";
        // Clang rejects specializing `Stay` in `acme` without `using namespace ::legacy;`,
        // and rejects defining `stay_fn` in `acme` even with `using namespace ::legacy;`.
        clang(
            &sources,
            compat,
            &no_using.replace("legacy::Stay<int>", "acme::Stay<int>"),
            Some("no template named 'Stay'"),
        );
        clang(
            &sources,
            compat,
            &base.replace("legacy::stay_fn()", "acme::stay_fn()"),
            Some("does not match any declaration"),
        );
    }
}

#[test]
fn stranded_template_specializations_refuse() {
    // Primary template and explicit specialization on opposite sides of a split MUST refuse
    // explicit instantiations and member definitions at global scope in both directions.
    const STRANDED_SPEC: &str = "\
namespace legacy {
  template<class T> struct S { int f(); };
  template<> struct S<int> { int g() { return 1; } };
}
template<class T> int legacy::S<T>::f() { return 2; }
template struct legacy::S<char>;
";
    let sources = Sources::new("", STRANDED_SPEC);
    for compat in ["19", "22"] {
        // Case 1: template moves to `acme`, explicit spec stays in `legacy`.
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let session = cut_session(
                fe,
                STRANDED_SPEC,
                "template<> struct S<int>",
                SplitSide::Moved,
                SplitSide::Retained,
                &[],
            );
            let acme = NsRef::New(0);
            let f_id =
                ref_in(fe, STRANDED_SPEC, "legacy::S<T>::f()", "legacy::S<T>::", RefRole::Redecl);
            let inst_id =
                ref_in(fe, STRANDED_SPEC, "legacy::S<char>;", "legacy::", RefRole::SpecTarget);
            assert_eq!(
                respell_admissible(&session, f_id, 1, acme, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_member_declarator_admissible(&session, f_id, 1, acme, Unrooted),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, inst_id, 1, acme, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible(&session, inst_id, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_admissible_projected(&session, inst_id, 1, false),
                Err(R::QualifierUnstable)
            );
        });
        clang(
            &sources,
            compat,
            &STRANDED_SPEC
                .replacen("namespace legacy {", "namespace acme {", 1)
                .replace(
                    "  template<> struct S<int>",
                    "}\nnamespace legacy {\n  template<> struct S<int>",
                )
                .replace("legacy::S", "acme::S"),
            Some("no template named 'S'"),
        );

        // Case 2: template stays in `legacy`, explicit spec moves to `acme`.
        sources.check(compat, |fe| {
            let tu = NsRef::Real(fe.ast.tu);
            let session = cut_session(
                fe,
                STRANDED_SPEC,
                "template<> struct S<int>",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let inst_id =
                ref_in(fe, STRANDED_SPEC, "legacy::S<char>;", "legacy::", RefRole::SpecTarget);
            let f_id =
                ref_in(fe, STRANDED_SPEC, "legacy::S<T>::f()", "legacy::S<T>::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, inst_id, 0, tu, false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(respell_admissible(&session, f_id, 0, tu, false), Err(R::QualifierUnstable));
        });
    }
}

#[test]
fn split_class_nested_and_friend_redeclarations_refuse() {
    const SPLIT_CLASS: &str = "\
namespace legacy {
  struct C;
  struct C { int m(); };
}
int legacy::C::m() { return 3; }
";
    const STRANDED_NESTED: &str = "\
namespace legacy {
  struct Outer { struct Nested; };
  struct Outer::Nested { int g(); };
}
int legacy::Outer::Nested::g() { return 4; }
";
    const STRANDED_FRIEND: &str = "\
namespace legacy {
  struct Host { friend int fn(); };
  int fn();
}
int legacy::fn() { return 5; }
";

    for compat in ["19", "22"] {
        // Split class forward decl vs definition -> KeptClassRedeclaration.
        let s_class = Sources::new("", SPLIT_CLASS);
        s_class.check(compat, |fe| {
            let session = cut_session(
                fe,
                SPLIT_CLASS,
                "struct C { int m(); };",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let m_id = ref_in(fe, SPLIT_CLASS, "legacy::C::m()", "legacy::C::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, m_id, 1, NsRef::New(0), false),
                Err(R::KeptClassRedeclaration)
            );
            assert_eq!(
                respell_member_declarator_admissible(&session, m_id, 1, NsRef::New(0), Unrooted),
                Err(R::KeptClassRedeclaration)
            );
        });

        // Moving `Outer`, stranded out-of-line `Outer::Nested` in `legacy`.
        let s_nested = Sources::new("", STRANDED_NESTED);
        s_nested.check(compat, |fe| {
            let session = cut_session(
                fe,
                STRANDED_NESTED,
                "struct Outer::Nested",
                SplitSide::Moved,
                SplitSide::Retained,
                &[],
            );
            let g_id = ref_in(
                fe,
                STRANDED_NESTED,
                "legacy::Outer::Nested::g()",
                "legacy::Outer::Nested::",
                RefRole::Redecl,
            );
            assert_eq!(
                respell_admissible(&session, g_id, 1, NsRef::New(0), false),
                Err(R::QualifierUnstable)
            );
        });

        // Moving `fn`, stranded unqualified friend in `legacy`.
        let s_friend = Sources::new("", STRANDED_FRIEND);
        s_friend.check(compat, |fe| {
            let session = cut_session(
                fe,
                STRANDED_FRIEND,
                "  int fn();",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let fn_id = ref_in(fe, STRANDED_FRIEND, "legacy::fn()", "legacy::", RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, fn_id, 1, NsRef::New(0), false),
                Err(R::QualifierUnstable)
            );
            assert_eq!(
                respell_namespace_declarator_admissible(
                    &session,
                    fn_id,
                    1,
                    NsRef::New(0),
                    Unrooted
                ),
                Err(R::QualifierUnstable)
            );
        });
    }
}

#[test]
fn non_enclosing_namespace_definitions_refuse() {
    const SRC: &str = "\
namespace legacy {
  namespace sub {
    template<class T> struct S { int f(); };
    template<class T> int ft(T x) { return int(x); }
    int fn();
  }
}
namespace legacy {
  template<class T> int sub::S<T>::f() { return 1; }
  template<> struct sub::S<int> { int g() { return 2; } };
  template struct sub::S<char>;
  template<> int sub::ft<int>(int x) { return x + 3; }
  template int sub::ft<long>(long);
  int sub::fn() { return 4; }
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        // Direction A: opening 0 moves to `acme::sub`, opening 1 stays in `legacy` (does not enclose `acme::sub`).
        // Direction B: opening 0 stays in `legacy::sub`, opening 1 moves to `acme` (does not enclose `legacy::sub`).
        for move_first in [true, false] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let tu = NsRef::Real(ast.tu);
                let roots = legacy_openings(fe);
                let moved_op = if move_first { roots[0] } else { roots[1] };
                let session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[moved_op],
                    acme,
                    &[],
                )
                .unwrap();
                let sub_owner =
                    session.projected_owner(find_decl(fe, "fn", DeclKind::Function)).unwrap();
                for (needle, prefix, role, rooted_tag_def) in [
                    ("sub::S<T>::f()", "sub::S<T>::", RefRole::Redecl, false),
                    ("sub::S<int>", "sub::", RefRole::SpecTarget, true),
                    ("sub::S<char>;", "sub::", RefRole::SpecTarget, false),
                    ("sub::ft<int>", "sub::", RefRole::SpecTarget, false),
                    ("sub::ft<long>", "sub::", RefRole::SpecTarget, false),
                    ("sub::fn()", "sub::", RefRole::Redecl, false),
                ] {
                    let id = ref_in(fe, SRC, needle, prefix, role);
                    assert_eq!(
                        respell_admissible(&session, id, 0, tu, false),
                        Err(R::QualifierUnstable),
                        "c{compat} move_first={move_first}: as-written {needle}"
                    );
                    assert_eq!(
                        respell_admissible(&session, id, 1, sub_owner, false),
                        Err(R::QualifierUnstable),
                        "c{compat} move_first={move_first}: unrooted {needle}"
                    );
                    let expected_rooted = if rooted_tag_def {
                        Err(R::GccPortability)
                    } else {
                        Err(R::QualifierUnstable)
                    };
                    assert_eq!(
                        respell_admissible(&session, id, 1, sub_owner, true),
                        expected_rooted,
                        "c{compat} move_first={move_first}: rooted {needle}"
                    );
                }
                let member_id = ref_in(fe, SRC, "sub::S<T>::f()", "sub::S<T>::", RefRole::Redecl);
                assert_eq!(
                    respell_member_declarator_admissible(
                        &session, member_id, 1, sub_owner, Unrooted
                    ),
                    Err(R::QualifierUnstable)
                );
                let func_id = ref_in(fe, SRC, "sub::fn()", "sub::", RefRole::Redecl);
                assert_eq!(
                    respell_namespace_declarator_admissible(
                        &session, func_id, 1, sub_owner, Unrooted
                    ),
                    Err(R::QualifierUnstable)
                );
            });
        }

        let broken = SRC
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("sub::", "::acme::sub::");
        clang(&sources, compat, &broken, Some("does not enclose namespace"));
    }
}

fn check_declarator_type_scope_shadows(
    lookup: &NamespaceLookupAt<'_, '_>,
    fe: &FrontEnd<'_, '_>,
    src: &str,
    compat: &str,
) {
    let ast = fe.ast;
    let m_decl = ast.definition(find_decl(fe, "m", DeclKind::CXXMethod)).unwrap();
    let m_body = at(fe, src, "return Param");
    assert!(
        lookup
            .check_declarator_type_scope(
                m_body,
                m_decl,
                DeclName::ident(ast.symbols().intern("ClearName")),
                LookupKind::Ordinary,
            )
            .is_ok()
    );
    for shadowed in ["Shadow", "Param", "T"] {
        assert!(
            lookup
                .check_declarator_type_scope(
                    m_body,
                    m_decl,
                    DeclName::ident(ast.symbols().intern(shadowed)),
                    LookupKind::Ordinary,
                )
                .is_err(),
            "c{compat}: expected local/class/template shadow for {shadowed}"
        );
    }
}

#[test]
fn direct_declarative_ownership_and_declarator_type_scope_in_split() {
    const SRC: &str = "\
namespace legacy {
  int keep = 1;
  inline namespace v1 {
    template<class T> struct Box {
      int Shadow;
      int m(int Param);
    };
  }
}
template<class T> int legacy::Box<T>::m(int Param) { return Param + Shadow; }
template<> struct legacy::Box<int> { int x = 1; };
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let legacy_op = opening(fe, "main.cpp", "legacy");
            let v1_op = opening(fe, "main.cpp", "v1");
            let lookup = NamespaceLookupAt::with_split_segments(
                ast,
                fe.sm,
                &[SplitSegment {
                    opening: legacy_op,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                }],
                acme,
                &[],
            )
            .unwrap();
            let box_tmpl = find_decl(fe, "Box", DeclKind::ClassTemplate);
            let v1_new = lookup.projected_owner(box_tmpl).unwrap().unwrap();
            let acme_new = lookup.projected_namespace(v1_new).unwrap().parent.unwrap();
            assert!(matches!(v1_new, NsRef::New(_)) && matches!(acme_new, NsRef::New(_)));

            let spec_loc = at_with_prefix(fe, SRC, "legacy::Box<int>", "legacy::");
            let spelling = DeclarativeSpelling::QualifiedSpecialization { rooted: false };
            assert_eq!(
                lookup.declarative_ownership_at(
                    spec_loc,
                    ast.tu,
                    Some(v1_new),
                    box_tmpl,
                    LookupKind::Ordinary,
                    spelling
                ),
                Ok(DeclarativeOwnership::Owned)
            );
            assert_eq!(
                lookup.declarative_ownership_at(
                    spec_loc,
                    ast.tu,
                    Some(acme_new),
                    box_tmpl,
                    LookupKind::Ordinary,
                    spelling
                ),
                Ok(DeclarativeOwnership::Owned)
            );
            assert_eq!(
                lookup.declarative_ownership_at(
                    spec_loc,
                    ast.tu,
                    Some(NsRef::Real(ast.primary_context(legacy_op))),
                    box_tmpl,
                    LookupKind::Ordinary,
                    spelling,
                ),
                Ok(DeclarativeOwnership::Unowned)
            );
            // Inside `acme::v1`, naming parent `acme` does not enclose `acme`, only semantic `acme::v1`.
            let inside_v1 = at(fe, SRC, "int Shadow;");
            assert_eq!(
                lookup.declarative_ownership_at(
                    inside_v1,
                    v1_op,
                    Some(acme_new),
                    box_tmpl,
                    LookupKind::Ordinary,
                    spelling
                ),
                Ok(DeclarativeOwnership::SemanticNamespaceOnly)
            );
            check_declarator_type_scope_shadows(&lookup, fe, SRC, compat);
        });
    }
}

#[test]
fn local_variables_and_parameters_report_not_namespace_member() {
    const SRC: &str = "\
struct Pair { int a; int b; };
namespace legacy {
  int ext_var = 10;
  int keep = 1;
  int compute(int param) {
    extern int ext_var;
    int local = param + 1;
    static int slocal = 2;
    Pair p{local, slocal};
    auto [first, second] = p;
    return param + local + slocal + first + second + ext_var;
  }
}
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let tu = NsRef::Real(ast.tu);
            let legacy_ns = NsRef::Real(ast.primary_context(opening(fe, "main.cpp", "legacy")));
            let plain =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let split = cut_session(
                fe,
                SRC,
                "int compute(int param)",
                SplitSide::Retained,
                SplitSide::Moved,
                &[],
            );
            let acme_ns =
                split.projected_owner(find_decl(fe, "compute", DeclKind::Function)).unwrap();
            assert!(matches!(acme_ns, NsRef::New(_)));

            for (needle, prefix) in [
                ("return param +", "return "),
                ("+ local +", "+ "),
                ("+ slocal +", "+ "),
                ("+ first +", "+ "),
                ("+ second +", "+ "),
            ] {
                let id = ref_in(fe, SRC, needle, prefix, RefRole::Expr);
                assert_eq!(
                    plain.projected_ref_owner(id),
                    Err(R::NotNamespaceMember),
                    "plain owner {needle}"
                );
                assert_eq!(
                    respell_admissible(&plain, id, 0, tu, false),
                    Err(R::NotNamespaceMember),
                    "plain as-written {needle}"
                );
                assert_eq!(
                    requal_admissible(&plain, id, legacy_ns, true),
                    Err(R::NotNamespaceMember),
                    "plain requal {needle}"
                );
                assert_eq!(
                    split.projected_ref_owner(id),
                    Err(R::NotNamespaceMember),
                    "split owner {needle}"
                );
                assert_eq!(
                    respell_admissible(&split, id, 0, tu, false),
                    Err(R::NotNamespaceMember),
                    "split as-written {needle}"
                );
                assert_eq!(
                    requal_admissible(&split, id, acme_ns, true),
                    Err(R::NotNamespaceMember),
                    "split requal {needle}"
                );
            }

            // Control: block-scope `extern int ext_var;` IS a namespace member (not NotNamespaceMember).
            let ext_use = ref_in(fe, SRC, "+ ext_var;", "+ ", RefRole::Expr);
            assert_eq!(plain.projected_ref_owner(ext_use), Ok(legacy_ns));
        });
    }
}

#[test]
fn unified_split_decl_file_spans_handles_instantiated_static_members() {
    const SRC: &str = "\
namespace legacy {
  template<class T> struct Box { static int h; };
  template<class T> int Box<T>::h = 7;
  int move_me() { return Box<int>::h; }
}
template struct legacy::Box<char>;
";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let op = opening(fe, "main.cpp", "legacy");
            // Verify `is_split_instantiation_backing` identifies the instantiated static data member
            // and `split_decl_file_spans` returns non-empty file spans for written members.
            let mut saw_backing = false;
            for d in ast.members(op) {
                if is_split_instantiation_backing(ast, d) {
                    saw_backing = true;
                } else if !matches!(
                    ast.decls.get(d).kind(),
                    DeclKind::UsingShadow | DeclKind::Namespace
                ) && !ast.decls.get(d).has(DeclFlags::IMPLICIT)
                    && !ast.spec_info(d).is_some_and(|(_, s)| {
                        matches!(s.kind, SpecKind::ImplicitInstantiation | SpecKind::Undeclared)
                    })
                {
                    let spans = split_decl_file_spans(ast, fe.sm, d);
                    assert!(
                        !spans.is_empty() && spans.iter().all(Option::is_some),
                        "c{compat}: expected valid spans for {d:?} ({:?})",
                        ast.decls.get(d).kind()
                    );
                }
            }
            assert!(
                saw_backing,
                "c{compat}: expected instantiated static data member backing decl"
            );

            // Cut opening builds cleanly and certifies staying `Box<char>` while moving `move_me`.
            let session =
                cut_session(fe, SRC, "int move_me()", SplitSide::Retained, SplitSide::Moved, &[]);
            let inst_id = ref_in(fe, SRC, "legacy::Box<char>;", "legacy::", RefRole::SpecTarget);
            assert_eq!(
                respell_admissible(&session, inst_id, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );
        });

        let edited = SRC
            .replace("  int move_me()", "}\nnamespace acme {\n  int move_me()")
            .replace("return Box<int>::h;", "return legacy::Box<int>::h;")
            + "\nint main() { return acme::move_me() == 7 && legacy::Box<char>::h == 7 ? 0 : 1; }\n";
        clang(&sources, compat, &edited, None);
    }
}
