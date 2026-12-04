//! Exact-offset namespace respelling and declarative non-interference
//! ([basic.lookup.unqual], [namespace.qual], [dcl.type.elab], [lex.phases]).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::decl::DeclKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NewNs, NsCounterfactual, NsRef, lookup_in_namespace};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathUnit, FileEdit, MovedDecl, TextReplacement,
    run_exact_path,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{RequalReason, RequalSession, requal_admissible, respell_admissible};
use kiln_source::symbol::Symbol;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("kiln-ns-requal-{}-{serial}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, src: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, src).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn options() -> FrontEndOptions {
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    opts
}

fn parse(src: &str, check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) + Send) {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    parse_at(&path, src, check);
}

fn parse_at(
    path: &Path,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) + Send,
) {
    let args = ["-std=c++20", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, options(), |fe| check(fe, path, &args)).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    assert!(report.value.is_some(), "no translation unit");
}

fn name(ast: &Ast, text: &str) -> DeclName {
    DeclName::ident(ast.symbols().intern(text))
}

fn lookup(ast: &Ast, scope: DeclId, text: &str) -> DeclId {
    ast.lookup_local(scope, name(ast, text)).single().unwrap_or_else(|| panic!("one {text}"))
}

fn ns(ast: &Ast, path: &[&str]) -> DeclId {
    path.iter().fold(ast.tu, |scope, part| ast.first(lookup(ast, scope, part)))
}

fn row(fe: &FrontEnd<'_, '_>, offset: usize, role: RefRole) -> WrittenRefId {
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == role && fe.sm.expansion_loc(r.range.lo) == loc).then_some(id)
        })
        .unwrap_or_else(|| panic!("missing {role:?} row at offset {offset}"))
}

fn spell(ast: &Ast, parts: &[Symbol], rooted: bool) -> String {
    use std::fmt::Write as _;
    let mut spelling = if rooted { "::".to_owned() } else { String::new() };
    for &part in parts {
        write!(&mut spelling, "{}::", ast.symbols().as_str(part)).unwrap();
    }
    spelling
}

fn check_constant(src: &str, value: u8) {
    let check = format!("{src}\nstatic_assert(legacy::g() == {value});\n");
    parse(&check, |_, _, _| {});
}

#[test]
fn keeping_a_qualifier_rechecks_the_alias_after_the_move() {
    let src = concat!(
        "namespace other { inline namespace v1 { constexpr int f() { return 1; } } }\n",
        "namespace third { constexpr int f() { return 2; } }\n",
        "namespace AL = ::third;\n",
        "namespace legacy { namespace AL = ::other; }\n",
        "namespace acme { }\n",
        "namespace legacy { constexpr int g() { return AL::f(); } }\n",
    );
    let moved = src
        .replace("namespace legacy { namespace AL = ::other; }", "namespace legacy { }")
        .replace("namespace acme { }", "namespace acme { namespace AL = ::other; }");
    check_constant(src, 1);
    check_constant(&moved, 2);
    parse(src, |fe, _, _| {
        let (legacy, acme) = (ns(fe.ast, &["legacy"]), ns(fe.ast, &["acme"]));
        let alias = lookup(fe.ast, legacy, "AL");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(acme), alias)],
            remove: &[(NsRef::Real(legacy), alias)],
            ..NsCounterfactual::NONE
        };
        let r = row(fe, src.find("AL::f").unwrap() + "AL::".len(), RefRole::Expr);
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
        assert!(respell_admissible(&session, r, 0, NsRef::Real(fe.ast.tu), false).is_err());
        let proposed =
            respell_admissible(&session, r, 1, NsRef::Real(ns(fe.ast, &["other"])), true)
                .expect("replace the alias with its original namespace");
        let spelling = spell(fe.ast, &proposed, true);
        assert_eq!(spelling, "::other::");
        check_constant(&moved.replace("AL::f()", &(spelling + "f()")), 1);
    });
}

#[test]
fn keeping_an_unqualified_call_rechecks_directives_and_inline_namespaces() {
    let src = concat!(
        "namespace legacy { namespace p { inline namespace v1 { ",
        "constexpr int f() { return 1; } } } }\n",
        "constexpr int f() { return 2; }\n",
        "namespace legacy { using namespace ::legacy::p; }\n",
        "namespace acme { }\n",
        "namespace legacy { constexpr int g() { return f(); } }\n",
    );
    let moved = src
        .replace("namespace legacy { using namespace ::legacy::p; }", "namespace legacy { }")
        .replace("namespace acme { }", "namespace acme { using namespace ::legacy::p; }");
    check_constant(src, 1);
    check_constant(&moved, 2);
    parse(src, |fe, _, _| {
        let (legacy, acme) = (ns(fe.ast, &["legacy"]), ns(fe.ast, &["acme"]));
        let using = fe
            .ast
            .decls
            .ids()
            .find(|&d| fe.ast.decls.get(d).kind() == DeclKind::UsingDirective)
            .unwrap();
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(acme), using)],
            remove: &[(NsRef::Real(legacy), using)],
            ..NsCounterfactual::NONE
        };
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let pp = fe.pp.record().unwrap();
        let plain = RequalSession::new(fe.ast, fe.sm, pp, &NsCounterfactual::NONE);
        assert_eq!(respell_admissible(&plain, r, 0, NsRef::Real(fe.ast.tu), false), Ok(vec![]));
        let session = RequalSession::new(fe.ast, fe.sm, pp, &cf);
        assert!(respell_admissible(&session, r, 0, NsRef::Real(fe.ast.tu), false).is_err());
        let target = NsRef::Real(ns(fe.ast, &["legacy", "p"]));
        let proposed = requal_admissible(&session, r, target, true)
            .expect("P' still finds v1::f through the inline namespace");
        let spelling = spell(fe.ast, &proposed, true);
        assert_eq!(spelling, "::legacy::p::");
        check_constant(&moved.replace("return f();", &format!("return {spelling}f();")), 1);
    });
}

#[test]
fn full_lookup_set_matters_even_if_the_selected_overload_stays() {
    let src = concat!(
        "namespace parent { inline namespace v1 { int f(int); } }\n",
        "namespace legacy { using namespace ::parent; int g() { return parent::f(0); } }\n",
        "namespace parent { inline namespace v2 { int f(long); } }\n",
        "int h() { return parent::f(0); }\n",
    );
    parse(src, |fe, _, _| {
        let early = row(fe, src.find("f(0)").unwrap(), RefRole::Expr);
        let late = row(fe, src.rfind("f(0)").unwrap(), RefRole::Expr);
        let p = ns(fe.ast, &["parent"]);
        let v1 = NsRef::Real(ns(fe.ast, &["parent", "v1"]));
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let keep = |id| respell_admissible(&session, id, 0, NsRef::Real(fe.ast.tu), false);
        assert_eq!(keep(early), Ok(vec![]));
        assert_eq!(keep(late), Ok(vec![]));
        assert!(respell_admissible(&session, early, 1, v1, true).is_ok());
        assert!(respell_admissible(&session, late, 1, v1, true).is_err());
        let as_parent = respell_admissible(&session, late, 1, NsRef::Real(p), true).unwrap();
        assert_eq!(spell(fe.ast, &as_parent, true), "::parent::");
    });
}

#[test]
fn qualifying_a_call_cannot_remove_even_a_losing_adl_candidate() {
    let src = concat!(
        "namespace assoc { struct Arg {}; long f(Arg, long); }\n",
        "int f(assoc::Arg, int);\n",
        "int original() { return f(assoc::Arg{}, 0); }\n",
        "int qualified() { return ::f(assoc::Arg{}, 0); }\n",
    );
    parse(src, |fe, _, _| {
        let plain = row(fe, src.find("f(assoc::Arg{}").unwrap(), RefRole::Expr);
        let qualified = row(fe, src.rfind("f(assoc::Arg{}").unwrap(), RefRole::Expr);
        let tu = NsRef::Real(fe.ast.tu);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        assert_eq!(requal_admissible(&session, plain, tu, true), Err(RequalReason::HiddenEntity));
        assert_eq!(respell_admissible(&session, qualified, 0, tu, true), Ok(vec![]));
    });
}

#[test]
fn a_later_using_redeclaration_does_not_erase_the_earlier_shadow() {
    let src = concat!(
        "namespace old { constexpr int f() { return 1; } }\n",
        "namespace competitor { constexpr int f() { return 2; } }\n",
        "namespace target { using competitor::f; using namespace old; }\n",
        "constexpr int keep() { return old::f(); }\n",
        "namespace target { using competitor::f; }\n",
    );
    let changed = src.replace("return old::f();", "return ::target::f();");
    parse(&format!("{src}\nstatic_assert(keep() == 1);"), |_, _, _| {});
    parse(&format!("{changed}\nstatic_assert(keep() == 2);"), |_, _, _| {});
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.find("old::f()").unwrap() + "old::".len();
        let target = NsRef::Real(ns(fe.ast, &["target"]));
        assert!(respell_admissible(&session, row(fe, at, RefRole::Expr), 1, target, true).is_err());
    });
}

#[test]
fn replacing_a_prefix_keeps_the_suffix_and_checks_local_shadowing() {
    let src = concat!(
        "namespace library::a { int f(); }\n",
        "namespace old = library;\n",
        "int clear() { return old::a::f(); }\n",
        "int shadowed() {\n",
        "    struct library { struct a { static int f(); }; };\n",
        "    return old::a::f();\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let clear = row(fe, src.find("a::f()").unwrap() + "a::".len(), RefRole::Expr);
        let shadowed = row(fe, src.rfind("a::f()").unwrap() + "a::".len(), RefRole::Expr);
        let target = NsRef::Real(ns(fe.ast, &["library"]));
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let replaced = respell_admissible(&session, clear, 1, target, false).unwrap();
        assert_eq!(spell(fe.ast, &replaced, false), "library::");
        assert!(respell_admissible(&session, shadowed, 1, target, false).is_err());
        let rooted = respell_admissible(&session, shadowed, 1, target, true).unwrap();
        assert_eq!(spell(fe.ast, &rooted, true), "::library::");
    });
}

#[test]
fn macros_are_judged_at_the_name_and_not_at_other_offsets() {
    let src = concat!(
        "namespace target { int f(); }\n",
        "using namespace target;\n",
        "#define target wrong\n",
        "int blocked() { return f(); }\n",
        "#undef target\n",
        "int allowed() { return f(); }\n",
        "#define target wrong_again\n",
    );
    parse(src, |fe, _, _| {
        let target = ns(fe.ast, &["target"]);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let f = |offset| {
            requal_admissible(&session, row(fe, offset, RefRole::Expr), NsRef::Real(target), true)
        };
        assert_eq!(
            f(src.find("return f").unwrap() + "return ".len()),
            Err(RequalReason::QualifierIsMacro(fe.ast.symbols().intern("target")))
        );
        let parts = f(src.rfind("return f").unwrap() + "return ".len()).unwrap();
        assert_eq!(spell(fe.ast, &parts, true), "::target::");
    });
}

#[test]
fn moved_name_checks_the_known_paste_site_for_new_qualifier_macros() {
    let src = concat!(
        "namespace target { int f(); }\n",
        "namespace origin { using namespace ::target; int moved() { return f(); } }\n",
        "namespace dest { }\n",
        "#define target wrong\n",
        "namespace dest { }\n",
        "#undef target\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let origin = ns(ast, &["origin"]);
        let dest = NsRef::Real(ns(ast, &["dest"]));
        let target = NsRef::Real(ns(ast, &["target"]));
        let moved = lookup(ast, origin, "moved");
        let cf = NsCounterfactual {
            add: &[(dest, moved)],
            remove: &[(NsRef::Real(origin), moved)],
            ..NsCounterfactual::NONE
        };
        let r = row(fe, src.find("return f").unwrap() + "return ".len(), RefRole::Expr);
        let file = fe.main_file.unwrap();
        let opening = "namespace dest {";
        let at = |open: usize| fe.sm.loc(file, u32::try_from(open + opening.len()).unwrap());
        let record = fe.pp.record().unwrap();
        let early = [(moved, at(src.find(opening).unwrap()))];
        let session = RequalSession::with_placements(ast, fe.sm, record, &cf, &early).unwrap();
        assert_eq!(
            spell(ast, &requal_admissible(&session, r, target, true).unwrap(), true),
            "::target::"
        );
        let late = [(moved, at(src.rfind(opening).unwrap()))];
        let session = RequalSession::with_placements(ast, fe.sm, record, &cf, &late).unwrap();
        assert_eq!(
            requal_admissible(&session, r, target, true),
            Err(RequalReason::QualifierIsMacro(ast.symbols().intern("target")))
        );
    });
}

#[test]
fn qualifier_extent_checks_comments_and_physical_line_splices() {
    let prefix = "namespace legacy::a { int f(); }\n";
    for spelling in [
        "legacy::/*c*/a::f",
        "legacy /*c*/ :: a::f",
        "legacy::a::/**/f",
        "legacy::// comment\na::f",
        "legacy\\\n::a::f",
        "leg\\\nacy::a::f",
        "legacy :: a::f",
    ] {
        let src = format!("{prefix}int g() {{ return {spelling}(); }}\n");
        parse(&src, |fe, _, _| {
            let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let result =
                respell_admissible(&session, r, 2, NsRef::Real(ns(fe.ast, &["legacy", "a"])), true);
            if spelling == "legacy :: a::f" {
                assert_eq!(spell(fe.ast, &result.unwrap(), true), "::legacy::a::");
            } else {
                assert_eq!(result, Err(RequalReason::TriviaInExtent), "{spelling:?}");
            }
            if spelling == "legacy::/*c*/a::f" {
                // Starting on a nested-name-specifier component does not
                // exempt the remainder of the same written name.
                let head = row(fe, src.find(spelling).unwrap(), RefRole::Nns);
                assert_eq!(
                    requal_admissible(&session, head, NsRef::Real(fe.ast.tu), true),
                    Err(RequalReason::TriviaInExtent)
                );
            }
        });
    }
}

#[test]
fn trivia_inside_a_template_qualifier_is_reported_before_form_checks() {
    let src = concat!(
        "namespace legacy { template<class> struct V { static int f(); }; }\n",
        "int g() { return legacy::V</*c*/int>::f(); }\n",
    );
    parse(src, |fe, _, _| {
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(fe.ast, &["legacy"]));
        assert_eq!(
            respell_admissible(&session, r, 1, target, true),
            Err(RequalReason::TriviaInExtent)
        );
    });
}

#[test]
fn a_macro_spelled_prefix_has_the_macro_refusal() {
    let src = concat!(
        "namespace legacy::a { int f(); }\n",
        "#define L legacy\n",
        "int g() { return L::a::f(); }\n",
    );
    parse(src, |fe, _, _| {
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(fe.ast, &["legacy", "a"]));
        assert_eq!(
            respell_admissible(&session, r, 2, target, true),
            Err(RequalReason::QualifierIsMacro(fe.ast.symbols().intern("L")))
        );
    });
}

#[test]
fn cutting_a_multiply_entered_file_requires_cross_instance_evidence() {
    let src = concat!(
        "namespace one {\n#include \"part.h\"\n}\n",
        "namespace two {\n#include \"part.h\"\n}\n",
        "namespace dest { }\n",
        "int keep() { return two::f(); }\n",
    );
    let scratch = Scratch::new();
    scratch.write("part.h", "int f();\n");
    let path = scratch.write("test.cpp", src);
    parse_at(&path, src, |fe, _, _| {
        let ast = fe.ast;
        let one = ns(ast, &["one"]);
        let dest = NsRef::Real(ns(ast, &["dest"]));
        let f = lookup(ast, one, "f");
        let cf = NsCounterfactual {
            add: &[(dest, f)],
            remove: &[(NsRef::Real(one), f)],
            ..NsCounterfactual::NONE
        };
        let opening = "namespace dest {";
        let offset = u32::try_from(src.find(opening).unwrap() + opening.len()).unwrap();
        let paste = [(f, fe.sm.loc(fe.main_file.unwrap(), offset))];
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let check =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &paste)
                .and_then(|session| respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false));
        assert_eq!(check, Err(RequalReason::NoEvidence));
    });
}

#[test]
fn declarative_targets_can_use_the_same_namespace_spelling() {
    let src = concat!(
        "namespace legacy::a { int f(); int h(); }\n",
        "using legacy::a::h;\n",
        "using namespace legacy::a;\n",
        "namespace alias = legacy::a;\n",
        "int legacy::a::f() { return 0; }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (text, token, role, prefix) in [
            ("using legacy::a::h", "h", RefRole::UsingDecl, &["legacy", "a"][..]),
            ("using namespace legacy::a", "a", RefRole::UsingDirective, &["legacy"][..]),
            ("namespace alias = legacy::a", "a", RefRole::NamespaceAlias, &["legacy"][..]),
            ("int legacy::a::f", "f", RefRole::Redecl, &["legacy", "a"][..]),
        ] {
            let offset = src.find(text).unwrap() + text.len() - token.len();
            let r = row(fe, offset, role);
            let proposed = respell_admissible(
                &session,
                r,
                u8::try_from(prefix.len()).unwrap(),
                NsRef::Real(ns(fe.ast, prefix)),
                true,
            )
            .unwrap_or_else(|denied| panic!("{text} was refused: {denied:?}"));
            assert_eq!(spell(fe.ast, &proposed, true), format!("::{}::", prefix.join("::")));
        }
    });
}

#[test]
fn a_using_directive_is_not_in_effect_inside_its_own_operand() {
    let src = concat!(
        "namespace original { namespace target { using namespace ::original; } }\n",
        "namespace N { using namespace ::original::target; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("target").unwrap();
        let r = row(fe, at, RefRole::UsingDirective);
        assert!(respell_admissible(&session, r, 1, NsRef::Real(ast.tu), false).is_err());
        let original = NsRef::Real(ns(ast, &["original"]));
        let unchanged = respell_admissible(&session, r, 1, original, true).unwrap();
        assert_eq!(spell(ast, &unchanged, true), "::original::");
    });
}

#[test]
fn declaring_elaborated_tags_cannot_be_qualified() {
    let src = concat!(
        "namespace existing { struct Type {}; }\n",
        "namespace origin { void add(struct Newly*); void finds(struct Newly*); }\n",
        "namespace target {}\n",
    );
    parse(src, |fe, _, _| {
        let (origin, target) = (ns(fe.ast, &["origin"]), ns(fe.ast, &["target"]));
        let (add, finds) = (lookup(fe.ast, origin, "add"), lookup(fe.ast, origin, "finds"));
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(target), add), (NsRef::Real(target), finds)],
            remove: &[(NsRef::Real(origin), add), (NsRef::Real(origin), finds)],
            ..NsCounterfactual::NONE
        };
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let existing = NsRef::Real(ns(fe.ast, &["existing"]));
        let declared_at =
            fe.sm.loc(fe.main_file.unwrap(), u32::try_from(src.find("Newly").unwrap()).unwrap());
        let found = row(fe, src.rfind("Newly").unwrap(), RefRole::Type);
        assert_eq!(session.tag_refusal_at(declared_at), Ok(Some(RequalReason::DeclaresTag)));
        assert_eq!(
            requal_admissible(&session, found, existing, true),
            Err(RequalReason::FindsMovedTag)
        );
    });
}

#[test]
fn proposed_target_must_hold_the_moved_declaration_before_the_use() {
    let src = concat!(
        "namespace origin { int f(); }\n",
        "namespace target { }\n",
        "int kept() { return origin::f(); }\n",
        "namespace target { }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let origin = ns(ast, &["origin"]);
        let target = NsRef::Real(ns(ast, &["target"]));
        let f = lookup(ast, origin, "f");
        let cf = NsCounterfactual {
            add: &[(target, f)],
            remove: &[(NsRef::Real(origin), f)],
            ..NsCounterfactual::NONE
        };
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let opening = "namespace target {";
        let before = src.find(opening).unwrap() + opening.len();
        let after = src.rfind(opening).unwrap() + opening.len();
        let at = |off| fe.sm.loc(fe.main_file.unwrap(), u32::try_from(off).unwrap());
        let record = fe.pp.record().unwrap();
        let early = [(f, at(before))];
        let early = RequalSession::with_placements(ast, fe.sm, record, &cf, &early).unwrap();
        let path = respell_admissible(&early, r, 1, target, true).unwrap();
        assert_eq!(spell(ast, &path, true), "::target::");
        let late = [(f, at(after))];
        let late = RequalSession::with_placements(ast, fe.sm, record, &cf, &late).unwrap();
        assert_eq!(
            respell_admissible(&late, r, 1, target, true),
            Err(RequalReason::QualifierUnstable)
        );
    });
    let fixed = src
        .replacen("namespace origin { int f(); }", "namespace origin {}", 1)
        .replacen("namespace target { }", "namespace target { int f(); }", 1)
        .replace("return origin::f", "return ::target::f");
    parse(&fixed, |_, _, _| {});
}

#[test]
fn respell_can_name_a_namespace_created_at_the_known_paste() {
    let src = concat!("namespace old { int f(); }\n\n", "int kept() { return old::f(); }\n",);
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let old = ns(ast, &["old"]);
        let f = lookup(ast, old, "f");
        let fresh = NsRef::New(0);
        let cf = NsCounterfactual {
            new_ns: &[NewNs {
                parent: NsRef::Real(ast.tu),
                name: ast.symbols().intern("fresh"),
                inline: false,
            }],
            add: &[(fresh, f)],
            remove: &[(NsRef::Real(old), f)],
            ..NsCounterfactual::NONE
        };
        let at = u32::try_from(src.find("\n\n").unwrap() + 1).unwrap();
        let file = fe.main_file.unwrap();
        assert_eq!(fe.placement_admissible(file, at).unwrap().opening, ast.tu);
        let paste = [(f, fe.sm.loc(file, at))];
        let session =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &paste)
                .unwrap();
        let r = row(fe, src.rfind("f()").unwrap(), RefRole::Expr);
        let proposed = respell_admissible(&session, r, 1, fresh, true).unwrap();
        let qualifier = spell(ast, &proposed, true);
        assert_eq!(qualifier, "::fresh::");
        let actual = src
            .replace("namespace old { int f(); }", "namespace old {}\nnamespace fresh { int f(); }")
            .replace("old::f()", &(qualifier + "f()"));
        parse(&actual, |rewritten, _, _| {
            let ast = rewritten.ast;
            let after = row(rewritten, actual.rfind("f()").unwrap(), RefRole::Expr);
            assert_eq!(
                ast.written_refs.get(after).entity,
                Some(lookup(ast, ns(ast, &["fresh"]), "f"))
            );
        });
    });
}

fn check_paste(
    ast: &Ast,
    edited: &ExactPathUnit<'_, '_>,
    moved: DeclId,
    target: DeclId,
    common: DeclId,
    expected: &[(DeclId, &str, Vec<DeclId>)],
    edge: &str,
) {
    let new = edited.front_end.ast;
    let map = edited.decl_map;
    map.verify_invariants(ast, new).unwrap();
    let kept = map.get(moved).expect("moved signature maps");
    let project = |declaration| ast.first(map.pre_image(declaration).unwrap());
    assert_eq!(project(new.enclosing_namespace(kept)), target);
    let refs: Vec<_> = new
        .written_refs
        .iter()
        .filter(|(_, r)| r.enclosing == Some(kept) && r.role == RefRole::Expr)
        .map(|(_, r)| project(r.entity.unwrap()))
        .collect();
    assert_eq!(refs, ["f", "h"].map(|n| ast.first(lookup(ast, common, n))));
    for (scope, text, expected) in expected {
        let dst = map.get(*scope).unwrap();
        let actual =
            lookup_in_namespace(new, NsRef::Real(dst), name(new, text), &NsCounterfactual::NONE)
                .unwrap();
        assert_eq!(&actual.decls().map(project).collect::<Vec<_>>(), expected, "{text} {edge}");
    }
}

/// At both ends of the destination opening, compare every answered view
/// query with the independently parsed paste, projecting its declarations
/// through the exact-path map. Also check each inserted name's binding.
#[test]
fn accepted_insertions_preserve_namespace_view_answers_at_both_extremes() {
    let src = concat!(
        "namespace common { int f(); int h(); }\n",
        "namespace origin { using namespace ::common; int moved() { return f() + h(); } }\n",
        "namespace target { using namespace ::common; int anchor; }\n",
        "namespace target { int neighbor; }\n",
    );
    parse(src, |fe, path, args| {
        let ast = fe.ast;
        let origin = ns(ast, &["origin"]);
        let target = ns(ast, &["target"]);
        let common = ns(ast, &["common"]);
        let moved = lookup(ast, origin, "moved");
        let cf = NsCounterfactual {
            add: &[(NsRef::Real(target), moved)],
            remove: &[(NsRef::Real(origin), moved)],
            ..NsCounterfactual::NONE
        };
        let extent = ast.decl_extents.decl_file_range(moved, fe.sm).unwrap();
        let mut sites: Vec<_> = ast
            .written_refs
            .iter()
            .filter(|(_, r)| r.enclosing == Some(moved) && r.role == RefRole::Expr)
            .map(|(id, r)| {
                let (_, offset) = fe.sm.offset_of(r.range.lo).unwrap();
                (offset - extent.start, id)
            })
            .collect();
        assert_eq!(sites.len(), 2);
        sites.sort_by_key(|(offset, _)| std::cmp::Reverse(*offset));
        let queries = [origin, target, common].into_iter().flat_map(|scope| {
            ["moved", "anchor", "f", "h", "absent"].map(move |text| (scope, text))
        });
        let expected: Vec<_> = queries
            .filter_map(|(scope, text)| {
                let result =
                    lookup_in_namespace(ast, NsRef::Real(scope), name(ast, text), &cf).ok()?;
                Some((scope, text, result.decls().map(|d| ast.first(d)).collect::<Vec<_>>()))
            })
            .collect();
        assert!(!expected.is_empty());
        let cfg = ExactPathConfig::from_front_end(fe);
        let opening = src.find("namespace target { int neighbor; }").unwrap();
        let left = opening + "namespace target {".len();
        let right = opening + "namespace target { int neighbor; ".len();
        for (edge, offset) in [("after {", left), ("before }", right)] {
            let offset = u32::try_from(offset).unwrap();
            let file = fe.main_file.unwrap();
            let placement = fe.placement_admissible(file, offset).unwrap();
            assert_eq!(ast.first(placement.opening), target);
            let sites_at = [(moved, fe.sm.loc(file, offset))];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &sites_at)
                    .unwrap();
            let mut pasted = extent.text(fe.sm).unwrap().to_owned();
            for &(in_moved, id) in &sites {
                let proposal = requal_admissible(&session, id, NsRef::Real(common), true)
                    .expect("a rooted namespace spelling preserves the expression lookup");
                pasted.insert_str(in_moved as usize, &spell(ast, &proposal, true));
            }
            let insertion = format!("\n{pasted}\n");
            let start = offset - (extent.end - extent.start) + 1;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: path.to_path_buf(),
                    replacements: vec![
                        TextReplacement::delete(extent.start, extent.end),
                        TextReplacement::insert(offset, insertion),
                    ],
                }],
                moves: vec![MovedDecl {
                    decl: moved,
                    target_file: path.to_path_buf(),
                    target_start: start,
                    target_end: start + u32::try_from(pasted.len()).unwrap(),
                }],
                paste_floor: None,
            };
            let fresh =
                run_exact_path(ast, fe.sm, &cfg, "kiln++", args, options(), &edit, |edited| {
                    check_paste(ast, edited, moved, target, common, &expected, edge);
                })
                .unwrap();
            assert_eq!(fresh.report.errors, 0, "{:?}", fresh.report.first_error);
            assert!(fresh.report.value.is_some());
        }
    });
}
