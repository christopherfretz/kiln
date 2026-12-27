//! Exact-offset namespace respelling and declarative non-interference
//! ([basic.lookup.unqual], [namespace.qual], [dcl.type.elab], [lex.phases]).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::lookup::LookupKind;
use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{
    DeclarativeOwnership, DeclarativeSpelling, NamespaceLookupAt, NewNs, NsCounterfactual, NsRef,
    lookup_in_namespace,
};
use kiln_ast::written_refs::{RefRole, WrittenRefId};
use kiln_ast::{Ast, DeclId};
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathUnit, FileEdit, MovedDecl, TextReplacement,
    run_exact_path,
};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    MemberDeclaratorForm, RequalReason, RequalSession, requal_admissible, respell_admissible,
    respell_member_declarator_admissible,
};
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

fn parse<T: Send>(
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) -> T + Send,
) -> T {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    parse_at(&path, src, check)
}

fn parse_at<T: Send>(
    path: &Path,
    src: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) -> T + Send,
) -> T {
    parse_at_compat(path, src, 22, check)
}

fn parse_at_compat<T: Send>(
    path: &Path,
    src: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>, &Path, &[String]) -> T + Send,
) -> T {
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, options(), |fe| check(fe, path, &args)).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    report.value.expect("no translation unit")
}

fn assert_rejected(src: &str) {
    let scratch = Scratch::new();
    let path = scratch.write("test.cpp", src);
    let args = ["-std=c++20", "-fsyntax-only", path.to_str().unwrap()].map(str::to_owned);
    let report = run_front_end("kiln++", &args, options(), |_| {}).unwrap();
    assert!(report.errors > 0, "expected a rejected rewrite:\n{src}");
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

/// Shared agreement invariant (WP-5527 / WP-5534): on every reachable
/// macro-delivered `StringLiteral` in `ast`, every holder `h` returned by
/// `stringized_literal_holders` agrees identically with
/// `stringized_literal_kind_in(session, h.holder, lit)`.
fn assert_all_holders_agree_with_kind_in(ast: &Ast, session: &RequalSession<'_, '_>, ctx: &str) {
    let names = kiln_ast::dump::AstNames::new(ast);
    let reachable = ast.reachable_exprs();
    for (idx, &is_reach) in reachable.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
        if !is_reach {
            continue;
        }
        let lit = kiln_ast::ExprId::new(u32::try_from(idx).unwrap());
        if ast.exprs.get(lit).kind() != kiln_ast::expr::ExprKind::StringLiteral
            || !ast.string_token_locs(lit).any(|l| l.is_valid() && !l.is_file())
        {
            continue;
        }
        let res = kiln_driver::stringized_literal_holders(session, lit);
        for h in &res.holders {
            let kind_in = kiln_driver::stringized_literal_kind_in(session, h.holder, lit);
            assert_eq!(
                h.kind,
                kind_in,
                "{ctx}: stringized_literal_holders disagrees with stringized_literal_kind_in for holder {} ({:?}) on {lit:?}",
                names.decl_key(h.holder),
                h.holder,
            );
        }
    }
}

#[test]
fn respelling_uses_the_renamed_descendant_path() {
    let src = concat!(
        "#define VALUE 1\n",
        "namespace llvm { namespace yaml { constexpr int value = VALUE; } }\n",
        "constexpr int probe = ::llvm::yaml::value;\n",
    );
    let proposal = parse(src, |fe, _, _| {
        let llvm = ns(fe.ast, &["llvm"]);
        let yaml = ns(fe.ast, &["llvm", "yaml"]);
        let target = [fe.ast.symbols().intern("mason")];
        let cf = NsCounterfactual { rename_ns: &[(llvm, &target)], ..NsCounterfactual::NONE };
        let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
        let at = src.find("::llvm::yaml::value").unwrap() + "::llvm::yaml::".len();
        let r = row(fe, at, RefRole::Expr);
        assert!(respell_admissible(&session, r, 0, NsRef::Real(fe.ast.tu), true).is_err());
        let path = respell_admissible(&session, r, 2, NsRef::Real(yaml), true).unwrap();
        spell(fe.ast, &path, true)
    });
    assert_eq!(proposal, "::mason::yaml::");
    let edited =
        src.replace("namespace llvm", "namespace mason").replace("::llvm::yaml::", &proposal);
    parse(&format!("{edited}\nstatic_assert(probe == 1);"), |_, _, _| {});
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
        "int h() { int (*fp)(int) = &parent::f; return fp(0) + parent::f(0); }\n",
    );
    parse(src, |fe, _, _| {
        let early = row(fe, src.find("f(0)").unwrap(), RefRole::Expr);
        let late_addr =
            row(fe, src.find("&parent::f;").unwrap() + "&parent::".len(), RefRole::Expr);
        let late_call = row(fe, src.rfind("f(0)").unwrap(), RefRole::Expr);
        let p = ns(fe.ast, &["parent"]);
        let v1 = NsRef::Real(ns(fe.ast, &["parent", "v1"]));
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let keep = |id| respell_admissible(&session, id, 0, NsRef::Real(fe.ast.tu), false);
        assert_eq!(keep(early), Ok(vec![]));
        assert_eq!(keep(late_addr), Ok(vec![]));
        assert_eq!(keep(late_call), Ok(vec![]));
        assert!(respell_admissible(&session, early, 1, v1, true).is_ok());
        // Non-callee overload set (`&parent::f`) still requires the full lookup set.
        assert!(respell_admissible(&session, late_addr, 1, v1, true).is_err());
        // Direct qualified call (`parent::f(0)`) certifies dropping the losing overload (WP-5202).
        let as_v1 = respell_admissible(&session, late_call, 1, v1, true).unwrap();
        assert_eq!(spell(fe.ast, &as_v1, true), "::parent::v1::");
        let as_parent = respell_admissible(&session, late_addr, 1, NsRef::Real(p), true).unwrap();
        assert_eq!(spell(fe.ast, &as_parent, true), "::parent::");
    });
}

#[test]
fn qualifying_a_call_may_drop_a_losing_adl_candidate() {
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
        // The qualified set keeps the winner and drops only the losing
        // `assoc::f`: overload resolution selects `::f` again (WP-5135).
        assert_eq!(requal_admissible(&session, plain, tu, true), Ok(vec![]));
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
fn declaration_qualifiers_use_the_written_scope() {
    for (preamble, short_name, declaration, role) in [
        (
            "namespace N { namespace I { namespace J { template<class> int v = 0; } } }",
            "I::J",
            "template<> int ::N::I::J::v<int> = 1;",
            RefRole::SpecTarget,
        ),
        ("namespace P { namespace N { struct C; } }", "N", "struct P::N::C {};", RefRole::Redecl),
        (
            "namespace app { namespace core { int run(); } }",
            "core",
            "int app::core::run() { return 1; }",
            RefRole::Redecl,
        ),
    ] {
        let src = format!("{preamble}\n{declaration}");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let prefix =
                src.rfind(short_name).unwrap() + short_name.rfind("::").map_or(0, |i| i + 2);
            let tu = NsRef::Real(ast.tu);
            let terminal = src.rfind("::").unwrap() + 2;
            for r in [row(fe, prefix, RefRole::Nns), row(fe, terminal, role)] {
                assert_eq!(
                    respell_admissible(&session, r, 0, tu, false),
                    Ok(vec![]),
                    "{declaration}"
                );
                assert_eq!(
                    respell_admissible(&session, r, 1, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{declaration}",
                );
            }
        });
    }
}

#[test]
fn declaration_qualifier_can_shorten_when_written_scope_has_the_same_namespace() {
    for definition in [
        "using namespace app; int app::core::run() { return 1; }",
        "namespace app { int app::core::run() { return 1; } }",
    ] {
        let src = format!("namespace app {{ namespace core {{ int run(); }} }}\n{definition}");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let r = row(fe, src.rfind("core::").unwrap(), RefRole::Nns);
            assert_eq!(respell_admissible(&session, r, 1, NsRef::Real(ast.tu), false), Ok(vec![]));
        });
    }
}

#[test]
fn dependent_signature_qualifiers_keep_their_written_spelling() {
    let src = concat!(
        "template<class T> struct Pred {\n",
        "  static constexpr bool value = true, other = true;\n",
        "  static constexpr int n = 3, m = 4; };\n",
        "constexpr bool take(bool b) { return b; }\n",
        "template<class T> requires (take(Pred<T>::value && Pred<T>::other)) void f() {}\n",
        "template void f<int>();\n",
        "template<class T> auto ret() -> decltype(Pred<T>::n) { return 0; }\n",
        "template auto ret<int>() -> const int;\n",
        "template<class T> void parm(decltype(Pred<T>::m)) {}\n",
        "template void parm<int>(const int);\n",
        "template<class T> void ex(void(*)() noexcept(Pred<T>::value)) {}\n",
        "template void ex<int>(void(*)() noexcept);\n",
        "template<class T> void bound(int (&)[Pred<T>::n]) {}\n",
        "template void bound<int>(int (&)[3]);\n",
        "template<int> struct Num {};\n",
        "template<class T> void nttp(Num<Pred<T>::n>) {}\n",
        "template void nttp<int>(Num<3>);\n",
        "template<class T> bool body() { return Pred<T>::value; }\n",
        "template bool body<int>();\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        let names: Vec<_> = src.match_indices("Pred<T>::").map(|(at, _)| at).collect();
        let (&body, signature) = names.split_last().unwrap();
        assert_eq!(signature.len(), 7);
        for &at in signature {
            let id = row(fe, at, RefRole::Nns);
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 0, tu, true),
                Err(RequalReason::DependentName),
                "line starting at byte {at}"
            );
        }
        assert_eq!(
            respell_admissible(&session, row(fe, body, RefRole::Nns), 0, tu, true),
            Ok(vec![])
        );
    });
}

#[test]
fn dependent_signature_also_refuses_relative_qualifier_changes() {
    let src = concat!(
        "namespace N { template<class> struct Pred { static constexpr bool value = true; }; }\n",
        "using namespace N;\n",
        "template<class T> requires (N::Pred<T>::value) void f() {}\n",
        "template void f<int>();\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        let id = row(fe, src.rfind("Pred<T>::").unwrap(), RefRole::Nns);
        assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
        assert_eq!(
            respell_admissible(&session, id, 1, tu, false),
            Err(RequalReason::DependentName)
        );
    });
}

#[test]
fn signatures_protect_concept_and_variable_template_ids_and_used_aliases() {
    let src = concat!(
        "namespace N::Y { template<class> concept C = true; ",
        "template<class> constexpr bool v = true; template<class> constexpr int n = 2; ",
        "bool f(int); bool f(long); bool unused(int); }\n",
        "template<class T> requires (N::Y::C<T>) void concept_id() {}\n",
        "template<class T> requires (N::Y::v<T>) void var_id() {}\n",
        "template<class T> void bound(int (&)[N::Y::n<T>]) {}\n",
        "template<int> struct Num {};\n",
        "template<class T> void nttp(Num<N::Y::n<T>>) {}\n",
        "template<class T> auto result() -> decltype(N::Y::n<T>) { return 2; }\n",
        "template<class T> using Alias = decltype(N::Y::f(T{}));\n",
        "template<class T> using Unused = decltype(N::Y::unused(T{}));\n",
        "template<class T> void takes_alias(Alias<T>) {}\n",
        "template void takes_alias<int>(bool);\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, _) in src.match_indices("N::Y::") {
            let unused = src[at..].starts_with("N::Y::unused");
            let id = row(fe, at + 3, RefRole::Nns);
            let expected = if unused { Ok(vec![]) } else { Err(RequalReason::DependentName) };
            assert_eq!(respell_admissible(&session, id, 0, tu, true), expected, "byte {at}");
            if !unused {
                let role =
                    if src[at..].starts_with("N::Y::C") { RefRole::Concept } else { RefRole::Expr };
                let terminal = row(fe, at + 6, role);
                assert_eq!(
                    respell_admissible(&session, terminal, 0, tu, true),
                    expected,
                    "terminal at byte {at}"
                );
            }
        }
    });
}

#[test]
fn a_qualified_resolved_function_keeps_its_symbol_with_an_adl_capable_argument() {
    let src = concat!(
        "namespace N::Y { bool f(int); }\n",
        "namespace Other { struct Arg { operator int() const; }; bool f(Arg); }\n",
        "using namespace N::Y;\n",
        "template<class T> using Qualified = decltype(N::Y::f(T{}));\n",
        "template<class T> using Unqualified = decltype(f(T{}));\n",
        "template<class T> void qualified(Qualified<T>) {}\n",
        "template<class T> void unqualified(Unqualified<T>) {}\n",
        "template void qualified<Other::Arg>(bool);\n",
        "template void unqualified<Other::Arg>(bool);\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        let qualified = src.find("N::Y::f(T{})").unwrap();
        for (offset, role) in [(3, RefRole::Nns), (6, RefRole::Expr)] {
            let id = row(fe, qualified + offset, role);
            assert_eq!(respell_admissible(&session, id, 0, tu, true), Ok(vec![]));
        }
        let pos = src.find("decltype(f(T{})").unwrap() + "decltype(".len();
        let id = row(fe, pos, RefRole::Expr);
        let target = NsRef::Real(ns(fe.ast, &["N", "Y"]));
        assert!(requal_admissible(&session, id, target, true).is_err());
    });
}

#[test]
fn defaults_bodies_and_type_only_names_keep_ordinary_qualifier_checks() {
    let src = concat!(
        "template<class T> struct Pred { using Type = int; ",
        "static constexpr int n = 2; static constexpr bool v = true; };\n",
        "template<class T> void defaults(int = Pred<T>::n) noexcept(Pred<T>::v) {}\n",
        "template<class T, int = Pred<T>::n> void template_default() {}\n",
        "template<class T> auto type_only(typename Pred<T>::Type) -> typename Pred<T>::Type;\n",
        "template<class T> void body() { static_assert(Pred<T>::v); ",
        "  [] { return Pred<T>::n; }(); }\n",
        "template<class T, int> struct Partial;\n",
        "template<class T> struct Partial<T, Pred<T>::n> {};\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, _) in src.match_indices("Pred<T>::") {
            let id = row(fe, at, RefRole::Nns);
            assert_eq!(respell_admissible(&session, id, 0, tu, true), Ok(vec![]), "byte {at}");
        }
    });
}

#[test]
fn explicit_instantiation_uses_its_own_scope_after_specialization() {
    let src = concat!(
        "namespace N { namespace M { template<class> struct C {}; ",
        "template<> struct C<int> {}; } }\n",
        "extern template struct N::M::C<int>;\n",
        "namespace N { template struct N::M::C<int>; }\n",
        "namespace N { template<class> struct D {}; template<> struct D<int> {}; }\n",
        "template struct N::D<int>;\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (start, expected) in [
            (src.find("N::M::C<int>").unwrap(), Err(RequalReason::QualifierUnstable)),
            (src.rfind("N::M::C<int>").unwrap(), Ok(vec![])),
        ] {
            let target = row(fe, start + 6, RefRole::SpecTarget);
            let owner = fe.ast.written_refs.declared(target).unwrap();
            for id in [row(fe, start + 3, RefRole::Nns), target] {
                assert_eq!(fe.ast.written_refs.get(id).enclosing, Some(owner));
                assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
                assert_eq!(respell_admissible(&session, id, 1, tu, false), expected);
            }
        }
        let id = row(fe, src.rfind("D<int>").unwrap(), RefRole::SpecTarget);
        assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
        assert_eq!(
            respell_admissible(&session, id, 1, tu, false),
            Err(RequalReason::QualifierUnstable),
        );
    });
}

#[test]
fn explicit_instantiation_scope_includes_its_surrounding_namespace() {
    for closes_namespace in [false, true] {
        let scratch = Scratch::new();
        let inst = "template struct N::M::C<int>;\n";
        let header = if closes_namespace { format!("}}\n{inst}") } else { inst.to_owned() };
        scratch.write("inst.h", &header);
        let src = concat!(
            "namespace N::M { template<class> struct C {}; template<> struct C<int> {}; }\n",
            "namespace N {\n",
            "#include \"inst.h\"\n",
        );
        let src = if closes_namespace { src.to_owned() } else { format!("{src}}}\n") };
        let path = scratch.write("test.cpp", &src);
        parse_at(&path, &src, |fe, _, _| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let offset = u32::try_from(header.find("C<int>").unwrap()).unwrap();
            let (id, r) =
                fe.ast
                    .written_refs
                    .iter()
                    .find(|(_, r)| {
                        r.role == RefRole::SpecTarget
                            && fe.sm.offset_of(r.range.lo).is_some_and(|(file, at)| {
                                Some(file) != fe.main_file && at == offset
                            })
                    })
                    .unwrap();
            assert_eq!(r.enclosing, fe.ast.written_refs.declared(id));
            let expected =
                if closes_namespace { Err(RequalReason::QualifierUnstable) } else { Ok(vec![]) };
            assert_eq!(
                respell_admissible(&session, id, 1, NsRef::Real(fe.ast.tu), false),
                expected
            );
        });
    }
}

#[test]
fn declaration_type_names_use_scope_on_their_side_of_the_declarator_id() {
    let src = concat!(
        "namespace N { namespace Y { using X = int; }\n",
        "  Y::X f(Y::X); auto g() -> Y::X; extern Y::X x;\n",
        "  inline namespace I { Y::X h(); }\n",
        "  template<class> struct A { struct B; }; }\n",
        "N::Y::X N::f(N::Y::X x) { return x; }\n",
        "auto N::g() -> N::Y::X { return 1; }\n",
        "N::Y::X N::x = 0;\n",
        "N::Y::X N::I::h() { return 1; }\n",
        "template<> struct N::A<N::Y::X>::B {};\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (marker, after_id) in [
            ("N::Y::X N::f", false),
            ("N::Y::X x)", true),
            ("N::Y::X {", true),
            ("N::Y::X N::x", false),
            ("N::Y::X N::I::h", false),
            ("N::Y::X>::B", false),
        ] {
            let at = src.find(marker).unwrap();
            for (offset, role) in [(3, RefRole::Nns), (6, RefRole::Type)] {
                let id = row(fe, at + offset, role);
                assert_eq!(
                    respell_admissible(&session, id, 0, tu, false),
                    Ok(vec![]),
                    "{marker} {role:?}"
                );
                let expected =
                    if after_id { Ok(vec![]) } else { Err(RequalReason::QualifierUnstable) };
                assert_eq!(
                    respell_admissible(&session, id, 1, tu, false),
                    expected,
                    "{marker} {role:?}"
                );
            }
        }
    });
}

#[test]
fn declared_template_arguments_use_the_written_scope() {
    let src = concat!(
        "namespace Y { using X = long; }\n",
        "namespace N { namespace Y { using X = int; }\n",
        "  template<class> int v = 0; template<class> void g() {} }\n",
        "template<> int N::v<N::Y::X> = 1;\n",
        "template<> void N::g<N::Y::X>() {}\n",
        "namespace M { namespace B { using X = int; }\n",
        "  template<class> struct A; template<class> void f(B::X); }\n",
        "template<> struct M::A<M::B::X> {};\n",
        "template<> void M::f<M::B::X>(M::B::X) {}\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for marker in ["N::Y::X> = 1", "N::Y::X>()", "M::B::X> {}", "M::B::X>("] {
            let at = src.find(marker).unwrap();
            for (offset, role) in [(3, RefRole::Nns), (6, RefRole::Type)] {
                let id = row(fe, at + offset, role);
                assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
                assert_eq!(
                    respell_admissible(&session, id, 1, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "{marker} {role:?}",
                );
            }
        }
    });
    let control = "namespace N { namespace Y { using X = int; } template<class> void f(Y::X); }
                   template<> void N::f<N::Y::X>(N::Y::X) {}";
    parse(control, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let id = row(fe, control.rfind("N::Y::X").unwrap() + 6, RefRole::Type);
        assert_eq!(respell_admissible(&session, id, 1, NsRef::Real(fe.ast.tu), false), Ok(vec![]));
    });
}

#[test]
fn enum_base_uses_the_written_scope() {
    let src = concat!(
        "namespace N { namespace Y { using T = int; constexpr T k = 1; } ",
        "enum class E : Y::T; }\n",
        "enum class N::E : N::Y::T { one = N::Y::k };\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        let at = src.find("N::Y::T").unwrap();
        for (offset, role) in [(3, RefRole::Nns), (6, RefRole::Type)] {
            let id = row(fe, at + offset, role);
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 1, tu, false),
                Err(RequalReason::QualifierUnstable),
            );
        }
        let id = row(fe, src.find("N::Y::k").unwrap() + 6, RefRole::Expr);
        assert_eq!(respell_admissible(&session, id, 1, tu, false), Ok(vec![]));
    });
}

#[test]
fn friend_parameters_must_bind_in_both_scopes() {
    for (preamble, expected) in [
        ("namespace M::Y { using X = long; }", Err(RequalReason::QualifierUnstable)),
        ("", Err(RequalReason::QualifierUnstable)),
        ("namespace M { namespace Y = ::N::Y; }", Ok(vec![])),
    ] {
        let src = format!(
            "namespace N {{ namespace Y {{ using X = int; }} void g(Y::X); }}\n             {preamble}\nnamespace M {{ struct C {{ friend void N::g(N::Y::X); }}; }}"
        );
        parse(&src, |fe, _, _| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let tu = NsRef::Real(fe.ast.tu);
            let at = src.rfind("N::Y::X").unwrap();
            for (offset, role) in [(3, RefRole::Nns), (6, RefRole::Type)] {
                let id = row(fe, at + offset, role);
                assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
                assert_eq!(respell_admissible(&session, id, 1, tu, false), expected, "{preamble}");
            }
        });
    }
}

#[test]
fn qualified_friend_suffixes_need_a_common_lookup() {
    let src = concat!(
        "namespace N { namespace Y { constexpr bool b = true; using X = int; ",
        "template<class> concept C = true; }\n",
        "  void q() noexcept(Y::b); auto r() -> Y::X;\n",
        "  template<class T> void tq() noexcept(Y::b);\n",
        "  template<class T> void tr() requires Y::C<T>;\n",
        "  struct S { void m(Y::X) noexcept(Y::b); }; }\n",
        "namespace M { namespace Y { constexpr bool b = false; using X = long; ",
        "template<class> concept C = false; }\n",
        "  struct B {\n",
        "    friend void N::q() noexcept(N::Y::b);\n",
        "    friend auto N::r() -> N::Y::X;\n",
        "    template<class T> friend void N::tq() noexcept(N::Y::b);\n",
        "    template<class T> friend void N::tr() requires N::Y::C<T>;\n",
        "    friend void N::S::m(N::Y::X) noexcept(N::Y::b); }; }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, _) in src.match_indices("N::Y::") {
            let member_param = src[at..].starts_with("N::Y::X) noexcept");
            let expected =
                if member_param { Ok(vec![]) } else { Err(RequalReason::QualifierUnstable) };
            let id = row(fe, at + 3, RefRole::Nns);
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]), "{at}");
            assert_eq!(respell_admissible(&session, id, 1, tu, false), expected, "{at}");
        }
    });
}

#[test]
fn rooted_friend_suffix_does_not_use_the_class_lookup() {
    let src = concat!(
        "namespace N { namespace Y { using X = int; } void g(Y::X); }\n",
        "namespace Y = ::N::Y;\n",
        "namespace M { struct B { struct N {}; friend void ::N::g(::N::Y::X); }; }\n",
        "void local() { struct B { struct N {}; friend void ::N::g(::N::Y::X); }; }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, _) in src.match_indices("::N::Y::X") {
            let id = row(fe, at + 8, RefRole::Type);
            assert_eq!(respell_admissible(&session, id, 1, tu, true), Ok(vec![]));
        }
    });
}

#[test]
fn dependent_friend_target_needs_scope_evidence_for_relative_lookup() {
    let src = concat!(
        "namespace N { namespace Y { using X = int; } ",
        "template<class> struct C { void m(Y::X); }; }\n",
        "namespace M { template<class T> struct B { ",
        "friend void N::C<T>::m(::N::Y::X); }; }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        let id = row(fe, src.find("::N::Y::X").unwrap() + 8, RefRole::Type);
        assert_eq!(respell_admissible(&session, id, 0, tu, true), Ok(vec![]));
        assert_eq!(respell_admissible(&session, id, 1, tu, false), Err(RequalReason::NoEvidence),);
    });
}

#[test]
fn operator_template_arguments_use_their_written_declarator() {
    let src = concat!(
        "namespace Y { struct X {}; }\n",
        "namespace N { namespace Y { struct X {}; }\n",
        "  template<class T> struct C { template<class U> bool operator()(U) { return true; } ",
        "template<class U> bool operator<(U) { return true; } }; }\n",
        "template<> template<> bool N::C<int>::operator()<N::Y::X>(N::Y::X) { return false; }\n",
        "template<> template<> bool N::C<int>::operator< <N::Y::X>(N::Y::X) { return false; }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, _) in src.match_indices("N::Y::X>") {
            let id = row(fe, at + 3, RefRole::Nns);
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 1, tu, false),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });
}

#[test]
fn leading_type_can_be_written_in_an_include() {
    let scratch = Scratch::new();
    scratch.write("leading.h", "N::Y::X\n");
    let src = concat!(
        "namespace N { namespace Y { using X = int; } Y::X f(); }\n",
        "#include \"leading.h\"\n",
        "N::f() { return 0; }\n",
    );
    let path = scratch.write("test.cpp", src);
    parse_at(&path, src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(fe.ast.tu);
        for (at, role) in [(3, RefRole::Nns), (6, RefRole::Type)] {
            let (id, _) = fe
                .ast
                .written_refs
                .iter()
                .find(|(_, r)| {
                    r.role == role
                        && fe.sm.offset_of(r.range.lo).is_some_and(|(file, offset)| {
                            Some(file) != fe.main_file && offset == at
                        })
                })
                .unwrap();
            assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 1, tu, false),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });
}

#[test]
fn destructor_qualifier_uses_the_written_scope() {
    let src = "namespace N { struct D { ~D(); }; }\nN::D::~D() {}";
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let id = row(fe, src.find("D::~D").unwrap(), RefRole::Nns);
        let tu = NsRef::Real(fe.ast.tu);
        assert_eq!(respell_admissible(&session, id, 0, tu, false), Ok(vec![]));
        assert_eq!(
            respell_admissible(&session, id, 1, tu, false),
            Err(RequalReason::QualifierUnstable)
        );
    });
}

#[test]
fn alias_of_the_same_namespace_preserves_the_declaration_qualifier() {
    for (target, expected) in
        [("app::core", Ok(vec![])), ("elsewhere", Err(RequalReason::QualifierUnstable))]
    {
        let src = format!(
            "namespace app::core {{ int run(); }} namespace elsewhere {{ int run(); }}\n             namespace core = {target}; int app::core::run() {{ return 1; }}"
        );
        parse(&src, |fe, _, _| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let at = src.rfind("core::run").unwrap();
            let tu = NsRef::Real(fe.ast.tu);
            for (offset, role) in [(0, RefRole::Nns), (6, RefRole::Redecl)] {
                assert_eq!(
                    respell_admissible(&session, row(fe, at + offset, role), 1, tu, false),
                    expected,
                    "{target} {role:?}"
                );
            }
        });
    }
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
fn qualified_declarations_cannot_target_members_found_only_through_directives() {
    // [namespace.memdef] and [temp.expl.spec]. Ordinary qualified lookup
    // finds the same name, but neither form can declare it through a using-directive.
    for (src, original, proposed, new_ns, removed, role) in [
        (
            "namespace A { void f(); } namespace Q { using namespace A; } void A::f() {}",
            "A::f() {}",
            "::Q::f() {}",
            "Q",
            1,
            RefRole::Redecl,
        ),
        (
            "namespace A { namespace I { void f(); } using namespace I; } void A::I::f() {}",
            "A::I::f() {}",
            "::A::f() {}",
            "A",
            2,
            RefRole::Redecl,
        ),
        (
            "namespace A { template<class T> int f(T); } namespace Q { using namespace A; } \
             template<> int A::f(int) { return 1; }",
            "A::f(int)",
            "::Q::f(int)",
            "Q",
            1,
            RefRole::SpecTarget,
        ),
        (
            "namespace N { template<class T> struct X; } namespace B { using namespace N; } \
             struct Z { template<class T> friend struct N::X; };",
            "N::X",
            "::B::X",
            "B",
            1,
            RefRole::Elaborated,
        ),
        (
            "namespace N { void f(); } namespace B { using namespace N; } \
             struct Z { friend void N::f(); };",
            "N::f",
            "::B::f",
            "B",
            1,
            RefRole::Elaborated,
        ),
    ] {
        assert_rejected(&src.replace(original, proposed));
        parse(src, |fe, _, _| {
            let at = src.rfind(original).unwrap() + original.rfind("::").unwrap() + 2;
            let r = row(fe, at, role);
            let target = NsRef::Real(ns(fe.ast, &[new_ns]));
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_admissible(&session, r, removed, target, true),
                Err(RequalReason::QualifierUnstable),
                "{src}"
            );
        });
    }
}

#[test]
fn qualified_ordinary_friend_types_can_be_found_through_directives() {
    let src = concat!(
        "namespace N { struct A; } namespace B { using namespace N; }\n",
        "struct Z { friend struct N::A; };\n",
    );
    parse(&src.replace("N::A", "::B::A"), |_, _, _| {});
    parse(src, |fe, _, _| {
        let r = row(fe, src.rfind("N::A").unwrap() + "N::".len(), RefRole::Elaborated);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(fe.ast, &["B"]));
        let path = respell_admissible(&session, r, 1, target, true).unwrap();
        assert_eq!(spell(fe.ast, &path, true), "::B::");
    });
}

#[test]
fn qualified_declarations_may_use_an_enclosing_inline_namespace_path() {
    let src = concat!(
        "namespace A { inline namespace V { int f(); template<class T> int g(T); } }\n",
        "int A::V::f() { return 1; }\n",
        "template<> int A::V::g(int) { return 2; }\n",
    );
    parse(&src.replace("A::V::", "::A::"), |_, _, _| {});
    parse(src, |fe, _, _| {
        let target = NsRef::Real(ns(fe.ast, &["A"]));
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (needle, role) in [("f() {", RefRole::Redecl), ("g(int)", RefRole::SpecTarget)] {
            let r = row(fe, src.find(needle).unwrap(), role);
            let components = respell_admissible(&session, r, 2, target, true).unwrap();
            assert_eq!(spell(fe.ast, &components, true), "::A::");
        }
    });
}

#[test]
fn wp_4392_keeps_unqualified_explicit_specializations_in_inline_parents() {
    // [namespace.def.general] and [temp.expl.spec].
    for (src, needle) in [
        (
            "namespace N { inline namespace I { template<class> struct C {}; } \
             template<> struct C<int> {}; }",
            "C<int>",
        ),
        (
            "namespace N { inline namespace I { inline namespace J { template<class> struct C {}; } } } \
             namespace N { template<> struct C<int> {}; }",
            "C<int>",
        ),
        (
            "namespace N { inline namespace I { template<class T> int f(T); } \
             template<> int f(int) { return 7; } }",
            "f(int)",
        ),
        (
            "namespace N { inline namespace I { template<class> int v = 0; } \
             template<> int v<int> = 7; }",
            "v<int>",
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let r = row(fe, src.rfind(needle).unwrap(), RefRole::SpecTarget);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Ok(Vec::new()),
                "{src}"
            );
        });
    }
}

#[test]
fn unqualified_inline_parent_instantiation_can_reuse_a_specialization() {
    let src = concat!(
        "namespace N { inline namespace I { template<class T> struct C {}; }\n",
        "template<> struct C<int>;\n",
        "template<> struct C<int> {};\n",
        "template struct C<int>;\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ast.tu);
        for (at, _) in src.match_indices("C<int>") {
            let r = row(fe, at, RefRole::SpecTarget);
            assert_eq!(respell_admissible(&session, r, 0, target, false), Ok(Vec::new()));
        }
    });
}

#[test]
fn keeps_partial_specializations_and_instantiations_in_inline_parents() {
    let src = concat!(
        "namespace N { inline namespace I { inline namespace J {\n",
        "template<class T> struct C {}; template<class T> int v = 0;\n",
        "template<class T> int f(T) { return 0; }\n",
        "} } }\n",
        "namespace N {\n",
        "template<class T> struct C<T*> {}; template<class T> int v<T*> = 1;\n",
        "extern template struct C<short>; template struct C<long>;\n",
        "extern template int v<short>; template int v<long>;\n",
        "extern template int f(short); template int f(long);\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for token in
            ["C<T*>", "v<T*>", "C<short>", "C<long>", "v<short>", "v<long>", "f(short)", "f(long)"]
        {
            let r = row(fe, src.find(token).unwrap(), RefRole::SpecTarget);
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Ok(Vec::new()),
                "{token}"
            );
        }
    });
}

#[test]
fn ownership_requires_an_inline_path_at_every_step() {
    let src = concat!(
        "namespace N {\n",
        "inline namespace I { inline namespace J { template<class> struct Inline {}; void own_site(); } }\n",
        "namespace O { template<class> struct Ordinary {};\n",
        "inline namespace V { template<class> struct BehindOrdinary {}; } }\n",
        "namespace M { void inner_site(); }\n",
        "using namespace O;\n",
        "void site();\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let parent = ns(ast, &["N"]);
        let at = ast.decls.get(lookup(ast, parent, "site")).loc();
        let view = NamespaceLookupAt::new(ast, fe.sm, &NsCounterfactual::NONE).unwrap();
        for (scope, name, owns) in [
            (&["N", "I", "J"][..], "Inline", true),
            (&["N", "O"][..], "Ordinary", false),
            (&["N", "O", "V"][..], "BehindOrdinary", false),
        ] {
            let entity = lookup(ast, ns(ast, scope), name);
            assert_eq!(
                view.owns_at(
                    at,
                    parent,
                    None,
                    entity,
                    LookupKind::Ordinary,
                    DeclarativeSpelling::KeepUnqualifiedSpecialization,
                ),
                Ok(owns),
                "{name}"
            );
        }
        let sibling = ns(ast, &["N", "M"]);
        let at = ast.decls.get(lookup(ast, sibling, "inner_site")).loc();
        let entity = lookup(ast, ns(ast, &["N", "I", "J"]), "Inline");
        assert_eq!(
            view.owns_at(
                at,
                sibling,
                None,
                entity,
                LookupKind::Ordinary,
                DeclarativeSpelling::KeepUnqualifiedSpecialization,
            ),
            Ok(false),
            "the inline set of the enclosing namespace cannot own the template in its sibling"
        );
        let lexical_owner = ns(ast, &["N", "I", "J"]);
        let inside = ast.decls.get(lookup(ast, lexical_owner, "own_site")).loc();
        let qualified = DeclarativeSpelling::QualifiedSpecialization { rooted: false };
        for (loc, here, want) in [
            (at, sibling, DeclarativeOwnership::Unowned),
            (inside, lexical_owner, DeclarativeOwnership::SemanticNamespaceOnly),
        ] {
            assert_eq!(
                view.declarative_ownership_at(
                    loc,
                    here,
                    Some(NsRef::Real(parent)),
                    entity,
                    LookupKind::Ordinary,
                    qualified,
                ),
                Ok(want)
            );
        }
    });
}

#[test]
fn gcc_portability_refuses_rooted_class_and_enum_definition_heads() {
    for (declaration, definition) in [
        ("struct S;", "struct N::S {};"),
        ("template<class T> struct C;", "template<class T> struct N::C {};"),
        ("enum class E : int;", "enum class N::E : int {};"),
        ("struct A { struct B; };", "struct N::A::B {};"),
        (
            "template<class T> struct C { template<class U> struct D; };",
            "template<class T> template<class U> struct N::C<T>::D {};",
        ),
        (
            "template<class T> struct C { template<class U> struct D; };",
            "template<> template<> struct N::C<int>::D<int> {};",
        ),
        ("template<class T> struct C { struct D; };", "template<> struct N::C<int>::D {};"),
    ] {
        let src = format!("namespace N {{ {declaration} }}\n{definition}");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let r = row(fe, src.find("N::").unwrap(), RefRole::Nns);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), true),
                Err(RequalReason::GccPortability),
                "{definition}"
            );
            assert_eq!(
                requal_admissible(&session, r, NsRef::Real(ast.tu), true),
                Err(RequalReason::GccPortability),
                "{definition}"
            );
        });
    }
}

#[test]
fn qualified_templates_in_an_inline_child_report_gcc_portability() {
    let src = concat!(
        "namespace N { inline namespace I {\n",
        "template<class> struct C {}; template<class> int v = 0;\n",
        "template<class T> int f(T) { return 0; }\n",
        "template<> struct N::C<int> {}; template<class T> struct N::C<T*> {};\n",
        "template<> int N::v<int> = 1; template<class T> int N::v<T*> = 2;\n",
        "template<> int N::f<int>(int) { return 3; }\n",
        "template int N::f<short>(short); extern template int N::f<long>(long);\n",
        "template struct N::C<short>; extern template struct N::C<long>;\n",
        "template int N::v<short>; extern template int N::v<long>;\n",
        "} }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (at, _) in src.match_indices("N::") {
            let r = row(fe, at + "N::".len(), RefRole::SpecTarget);
            let reason =
                if src[at..].starts_with("N::C<short>") || src[at..].starts_with("N::C<long>") {
                    RequalReason::QualifierUnstable
                } else {
                    RequalReason::GccPortability
                };
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Err(reason),
                "{}",
                &src[at..]
            );
            if reason == RequalReason::GccPortability {
                let prefix = row(fe, at, RefRole::Nns);
                assert_eq!(
                    respell_admissible(&session, prefix, 0, NsRef::Real(ast.tu), false),
                    Err(reason),
                    "{}",
                    &src[at..]
                );
            }
        }
    });
}

#[test]
fn gcc_portability_allows_a_rooted_instantiation_of_an_existing_specialization() {
    let src = "namespace N { template<class> struct C {}; template<> struct C<int> {}; }\n\
               template struct ::N::C<int>;";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for r in [
            row(fe, src.rfind("N::").unwrap(), RefRole::Nns),
            row(fe, src.rfind("C<int>").unwrap(), RefRole::SpecTarget),
        ] {
            assert_eq!(respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false), Ok(vec![]));
        }
    });
}

#[test]
fn gcc_portability_allows_qualified_class_specialization_declarations() {
    for (declaration, token) in [
        ("template<> struct ::N::C<int>;", "C<int>"),
        ("template<class T> struct ::N::C<T*>;", "C<T*>"),
        ("namespace N { template<> struct N::C<int>; }", "C<int>"),
    ] {
        let src = format!("namespace N {{ template<class> struct C {{}}; }}\n{declaration}");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let target = NsRef::Real(ns(ast, &["N"]));
            let r = row(fe, src.find(token).unwrap(), RefRole::SpecTarget);
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Ok(Vec::new()),
                "{declaration}"
            );
            let rooted = declaration.contains("::N");
            let path = respell_admissible(&session, r, 1, target, rooted).unwrap();
            assert_eq!(spell(ast, &path, rooted), if rooted { "::N::" } else { "N::" });
        });
    }
}

#[test]
fn gcc_portability_refusals_apply_to_direct_and_inline_owners() {
    // Clang 19/22 accept these added qualifications. GCC 16 rejects them.
    for inline in [false, true] {
        let primary = "template<class> struct C {}; template<class> int v = 0;";
        let decls =
            if inline { format!("inline namespace I {{ {primary} }}") } else { primary.into() };
        let src = format!(
            "namespace N {{ {decls} \
             template<> struct C<int> {{}}; template<class T> struct C<T*> {{}}; \
             template<> int v<int> = 7; template<class T> int v<T*> = 7; \
             template int v<short>; extern template int v<long>; }}"
        );
        parse(&src, |fe, _, _| {
            let target = NsRef::Real(ns(fe.ast, &["N"]));
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for token in ["C<int>", "C<T*>", "v<int>", "v<T*>", "v<short>", "v<long>"] {
                let r = row(fe, src.find(token).unwrap(), RefRole::SpecTarget);
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, r, 0, target, rooted),
                        Err(RequalReason::GccPortability),
                        "{token}, inline={inline}, rooted={rooted}"
                    );
                }
            }
        });
        let src = format!(
            "namespace N {{ {decls} }} \
             template<> struct N::C<int> {{}}; template<class T> struct N::C<T*> {{}}; \
             template struct N::C<short>; template<> int N::v<int> = 7;"
        );
        parse(&src, |fe, _, _| {
            let target = NsRef::Real(ns(fe.ast, &["N"]));
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            for (token, portable_root) in
                [("C<int>", false), ("C<T*>", false), ("C<short>", true), ("v<int>", true)]
            {
                let r = row(fe, src.find(token).unwrap(), RefRole::SpecTarget);
                assert!(respell_admissible(&session, r, 1, target, false).is_ok());
                assert_eq!(
                    respell_admissible(&session, r, 1, target, true).map(|_| ()),
                    if portable_root { Ok(()) } else { Err(RequalReason::GccPortability) },
                    "{token}, inline={inline}"
                );
            }
        });
    }

    let src = concat!(
        "namespace N { inline namespace I { template<class> struct C {}; } }\n",
        "template<> struct N::I::C<int> {};\n",
        "template<> struct ::N::C<char> {};\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let target = NsRef::Real(ns(ast, &["N"]));
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let full = row(fe, src.find("C<int>").unwrap(), RefRole::SpecTarget);
        let path = respell_admissible(&session, full, 2, target, false).unwrap();
        assert_eq!(spell(ast, &path, false), "N::");
        assert_eq!(
            respell_admissible(&session, full, 2, target, true),
            Err(RequalReason::GccPortability)
        );
        let rooted = row(fe, src.find("C<char>").unwrap(), RefRole::SpecTarget);
        assert_eq!(
            respell_admissible(&session, rooted, 0, NsRef::Real(ast.tu), false),
            Err(RequalReason::GccPortability)
        );
    });
}

#[test]
fn qualified_template_prefixes_share_gcc_portability_refusals() {
    for (primary, directive, in_namespace, gcc_rejects) in [
        ("template<class> struct C {};", "template<> struct N::C<int> {};", true, true),
        ("template<class> struct C {};", "template<class T> struct N::C<T*> {};", true, true),
        (
            "inline namespace I { template<class> struct C {}; }",
            "template<> struct N::C<int> {};",
            true,
            true,
        ),
        (
            "inline namespace I { template<class> struct C {}; }",
            "template<class T> struct N::C<T*> {};",
            true,
            true,
        ),
        ("template<class> int v = 0;", "template<> int N::v<int> = 1;", true, true),
        ("template<class> int v = 0;", "template int N::v<int>;", true, true),
        ("template<class> int v = 0;", "template int N::v<int>;", false, false),
        (
            "inline namespace I { template<class> int v = 0; }",
            "template int N::v<int>;",
            true,
            true,
        ),
        ("template<class> struct C {};", "template<> struct N::C<int>;", true, false),
    ] {
        let src = if in_namespace {
            format!("namespace N {{ {primary} {directive} }}")
        } else {
            format!("namespace N {{ {primary} }} {directive}")
        };
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let prefix = src.find("N::").unwrap();
            let expected = if gcc_rejects { Err(RequalReason::GccPortability) } else { Ok(vec![]) };
            for (offset, role) in [(prefix, RefRole::Nns), (prefix + 3, RefRole::SpecTarget)] {
                let r = row(fe, offset, role);
                assert_eq!(
                    respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                    expected,
                    "{directive}, {role:?}, in_namespace={in_namespace}",
                );
            }
        });
    }
}

#[test]
fn every_component_of_a_nested_template_prefix_gets_the_portability_check() {
    let src = "namespace P { namespace N { template<class> struct C {}; \
               template<> struct P::N::C<int> {}; } }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let start = src.find("P::N::C").unwrap();
        for (at, role) in
            [(start, RefRole::Nns), (start + 3, RefRole::Nns), (start + 6, RefRole::SpecTarget)]
        {
            let r = row(fe, at, role);
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Err(RequalReason::GccPortability),
            );
        }
    });
}

#[test]
fn explicit_class_instantiation_uses_its_own_qualification_policy() {
    // All three compilers accept the instantiation. It names an enclosing
    // inline parent, which the exact ownership check still refuses.
    let src = "namespace N { inline namespace I { template<class> struct C {}; \
               template<> struct C<int> {}; template struct N::C<int>; } }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let r = row(fe, src.rfind("C<int>").unwrap(), RefRole::SpecTarget);
        assert_eq!(
            respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
            Err(RequalReason::QualifierUnstable),
        );
    });
}

#[test]
fn wp_4392_does_not_treat_inline_lookup_as_unqualified_declaration_ownership() {
    let src = "namespace N { inline namespace I { int f(); extern int v; } \
               int I::f() { return 7; } int I::v = 7; }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for needle in ["f() {", "v ="] {
            let r = row(fe, src.rfind(needle).unwrap(), RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false),
                Ok(Vec::new())
            );
            assert_eq!(
                respell_admissible(&session, r, 1, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });

    let src = "namespace N { inline namespace I { template<class> struct C {}; } \
               template<> struct I::C<int> {}; }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let r = row(fe, src.rfind("C<int>").unwrap(), RefRole::SpecTarget);
        assert_eq!(respell_admissible(&session, r, 0, NsRef::Real(ast.tu), false), Ok(Vec::new()));
        assert_eq!(
            respell_admissible(&session, r, 1, NsRef::Real(ast.tu), false),
            Err(RequalReason::QualifierUnstable)
        );
    });
}

#[test]
fn removing_a_leading_global_qualifier_must_not_merge_adjacent_tokens() {
    let src = concat!(
        "namespace N { void f(); } namespace M { using namespace N; }\n",
        "using namespace N; void returnf();\n",
        "void tight() { return::N::f(); }\n",
        "void spaced() { return ::N::f(); }\n",
        "void commented() { return/* separate tokens */::N::f(); }\n",
    );
    assert_rejected(&src.replace("return::N::", "returnM::"));
    parse(&src.replace("return::N::", "return"), |fe, _, _| {
        let r = row(fe, src.find("return::N::").unwrap(), RefRole::Expr);
        assert_eq!(fe.ast.written_refs.get(r).entity, Some(lookup(fe.ast, fe.ast.tu, "returnf")));
    });
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tight = row(fe, src.find("return::N::").unwrap() + "return::N::".len(), RefRole::Expr);
        let spaced =
            row(fe, src.find("return ::N::").unwrap() + "return ::N::".len(), RefRole::Expr);
        let comment = "return/* separate tokens */::N::";
        let commented = row(fe, src.find(comment).unwrap() + comment.len(), RefRole::Expr);
        for (target, prefix) in [(ns(fe.ast, &["M"]), "M::"), (fe.ast.tu, "")] {
            let target = NsRef::Real(target);
            assert_eq!(
                respell_admissible(&session, tight, 1, target, false),
                Err(RequalReason::QualifierGlues)
            );
            for clean in [spaced, commented] {
                let components = respell_admissible(&session, clean, 1, target, false).unwrap();
                assert_eq!(spell(fe.ast, &components, false), prefix);
            }
        }
    });
}

#[test]
fn leading_global_qualifiers_cannot_glue_across_a_line_comment() {
    let src = "using A = int; namespace N { struct C {}; } using N::C; A // return\nC::*p;\n";
    assert_rejected(&src.replace("\nC", "\n::N::C"));
    parse(src, |fe, _, _| {
        let r = row(fe, src.find("C::*").unwrap(), RefRole::Nns);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        assert_eq!(
            requal_admissible(&session, r, NsRef::Real(ns(fe.ast, &["N"])), true),
            Err(RequalReason::QualifierGlues)
        );
    });
    let safe = "namespace N { struct C {}; } using namespace N; int // return\nC::*p;\n";
    parse(&safe.replace("\nC", "\n::N::C"), |_, _, _| {});
    parse(safe, |fe, _, _| {
        let r = row(fe, safe.find("C::*").unwrap(), RefRole::Nns);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let proposal =
            requal_admissible(&session, r, NsRef::Real(ns(fe.ast, &["N"])), true).unwrap();
        assert_eq!(spell(fe.ast, &proposal, true), "::N::");
    });
}

#[test]
fn unsupported_spelling_requests_have_distinct_refusals() {
    use RequalReason as R;
    let src = concat!(
        "namespace N { void f(); struct S { S* self; }; }\n",
        "using namespace N;\n",
        "int operator+(S,S); int plus(S x) {return x+x;}\n",
        "template<class T> void dep(T t) { f(t); }\n",
        "struct B { int member; }; int projected(B& b) { return b.member; }\n",
        "void jump() { goto mark; mark:; }\n",
        "void qualified() { N::f(); }\n",
        "#define CALLEE f\n",
        "void from_macro() { CALLEE(); }\n",
    );
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(fe.ast, &["N"]));
        for (token, prefix, role, reason) in [
            ("N::f()", "N::", RefRole::Expr, R::NotLeader),
            ("x+x", "x", RefRole::Operator, R::NoNameToken),
            ("f(t)", "", RefRole::Expr, R::DependentName),
            ("S* self", "", RefRole::Type, R::InjectedClassName),
            ("b.member", "b.", RefRole::Member, R::NotNamespaceMember),
            ("using namespace N", "using namespace ", RefRole::UsingDirective, R::DeclarativeRow),
            ("goto mark", "goto ", RefRole::Label, R::UnsupportedForm),
        ] {
            let r = row(fe, src.find(token).unwrap() + prefix.len(), role);
            assert_eq!(requal_admissible(&session, r, target, true), Err(reason), "{token}");
        }
        // KM-3: the name written in the object-like macro's body lands once,
        // after `{`, so `#define CALLEE ::N::f` is certified.
        let r = row(fe, src.find("CALLEE()").unwrap(), RefRole::Expr);
        let path = requal_admissible(&session, r, target, true).unwrap();
        assert_eq!(spell(fe.ast, &path, true), "::N::");
    });
}

#[test]
fn missing_tag_or_declarative_evidence_is_refused() {
    use std::sync::Arc;

    use kiln_ast::written_refs::{RefLookup, RefQualifier, WrittenRef};
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_parse::{ConstexprLimits, ParseOptions};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_sema::target::{Arch, Target};
    use kiln_source::symbol::Interner;
    use kiln_source::{SourceManager, Span};

    let src = "namespace N { void f(struct Fresh*); }\n";
    let sm = SourceManager::new();
    let file = sm.add_virtual("tag.cpp", src.to_owned()).unwrap();
    let i = Arc::new(Interner::new());
    let diag = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { decl_extents: true, written_refs: true, ..Default::default() };
    let mut pp_opts = PpOptions::new(opts.std);
    pp_opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &diag, &i, pp_opts);
    pp.enter_main_file(file);
    let (mut tu, pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&i),
        &diag,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(diag.error_count(), 0);
    let record = pp.record().unwrap();
    let at = sm.loc(file, u32::try_from(src.find("Fresh").unwrap()).unwrap());
    let name = u32::try_from(src.find("f(").unwrap()).unwrap();
    let range = Span::new(sm.loc(file, name), sm.loc(file, name + 1));
    // The parser normally elides introductions that target no declaration.
    // Exercise the refusal for each missing target with explicit rows.
    let missing_targets = [
        (RefRole::Redecl, RequalReason::DeclaratorId),
        (RefRole::SpecTarget, RequalReason::DeclaratorId),
        (RefRole::Elaborated, RequalReason::FriendDeclares),
    ]
    .map(|(role, reason)| {
        let id = tu
            .ast
            .written_refs
            .push(WrittenRef {
                range,
                entity: None,
                found: None,
                enclosing: None,
                qualifier: RefQualifier::NONE,
                role,
                flags: 0,
                extra_flags: 0,
                how: RefLookup::None,
            })
            .unwrap();
        (id, reason)
    });
    let known = RequalSession::new(&tu.ast, &sm, record, &NsCounterfactual::NONE);
    assert_eq!(known.tag_refusal_at(at), Ok(Some(RequalReason::DeclaresTag)));
    for (id, reason) in missing_targets {
        assert_eq!(respell_admissible(&known, id, 0, NsRef::Real(tu.ast.tu), false), Err(reason));
    }
    tu.ast.written_refs.abandon_ns_layout();
    let missing = RequalSession::new(&tu.ast, &sm, record, &NsCounterfactual::NONE);
    assert_eq!(missing.tag_refusal_at(at), Err(RequalReason::NoEvidence));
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
        let adm = fe.placement_admissible(file, at);
        let rep = fe.placement_hazards(file, at, &kiln_driver::PlacementOptions::off());
        assert_eq!(rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), adm);
        assert_eq!(rep.blocking_hazards().count(), 0);
        assert_eq!(adm.unwrap().opening, ast.tu);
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
            let adm = fe.placement_admissible(file, offset);
            let rep = fe.placement_hazards(file, offset, &kiln_driver::PlacementOptions::off());
            assert_eq!(rep.verdict.as_ref().map(|e| e.placement).map_err(|&r| r), adm);
            assert_eq!(rep.blocking_hazards().count(), 0);
            let placement = adm.unwrap();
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

#[test]
fn a_forced_include_can_supply_the_previous_token() {
    let scratch = Scratch::new();
    let header = scratch
        .write("prefix.h", "namespace B { struct C { int m; }; }\nusing A = int;\nusing M = A\n");
    let src = "B::C::*;\n";
    let path = scratch.write("test.cpp", src);
    let args = [
        "-std=c++20",
        "-fsyntax-only",
        "-include",
        header.to_str().unwrap(),
        path.to_str().unwrap(),
    ]
    .map(str::to_owned);
    let report = run_front_end("kiln++", &args, options(), |fe| {
        let r = row(fe, 0, RefRole::Nns);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        assert_eq!(
            respell_admissible(&session, r, 0, NsRef::Real(fe.ast.tu), true),
            Err(RequalReason::NoEvidence)
        );
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    assert!(report.value.is_some());
}

#[test]
fn removing_qualification_can_enable_adl_for_a_call_split_by_an_include() {
    let scratch = Scratch::new();
    scratch.write("args.h", "(s)\n");
    let src = concat!(
        "namespace A { struct S {}; constexpr int f(S&) { return 2; } }\n",
        "namespace N { constexpr int f(...) { return 1; } }\n",
        "using namespace N;\n",
        "constexpr int use() { A::S s; return N::f\n",
        "#include \"args.h\"\n",
        "; }\n",
    );
    let path = scratch.write("test.cpp", &format!("{src}static_assert(use() == 1);\n"));
    parse_at(&path, src, |fe, _, _| {
        let r = row(fe, src.find("N::f").unwrap() + "N::".len(), RefRole::Expr);
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        assert_eq!(
            respell_admissible(&session, r, 1, NsRef::Real(fe.ast.tu), false),
            Err(RequalReason::HiddenEntity)
        );
    });
    let rewritten = src.replace("N::f", "f");
    let path = scratch.write("edited.cpp", &format!("{rewritten}static_assert(use() == 2);\n"));
    parse_at(&path, &rewritten, |_, _, _| {});
}

#[test]
fn the_lexical_namespace_must_enclose_the_qualified_declaration_target() {
    let src = concat!(
        "namespace N { inline namespace I { int f();\n",
        "int ::N::I::f() { return 0; }\n",
        "} }\n",
    );
    assert_rejected(&src.replace("::N::I::f", "::N::f"));
    parse(src, |fe, _, _| {
        let session =
            RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let r = row(fe, src.find("f() {").unwrap(), RefRole::Redecl);
        let target = NsRef::Real(ns(fe.ast, &["N"]));
        assert_eq!(
            respell_admissible(&session, r, 2, target, true),
            Err(RequalReason::QualifierUnstable)
        );
    });
}

/// The matrix starts from a spelling accepted by Clang 19, Clang 22 and
/// GCC 16. The generated expectations compare the shortened spelling's
/// compilation and defined symbols with its original on each compiler.
#[test]
fn generated_declarator_scope_matrix() {
    let cases = include_str!("ns_requal/scope-matrix.txt");
    let mut accepted = 0;
    let mut conservative = std::collections::BTreeMap::new();
    let mut unsound = Vec::new();
    let mut disagreed = Vec::new();
    for case in cases.split("// case ").skip(1) {
        let (info, src) = case.split_once('\n').unwrap();
        let mut parts = info.split_whitespace();
        let label = parts.next().unwrap();
        let verdict = parts.next().unwrap();
        let before = parts.next().unwrap();
        let after = parts.next().unwrap_or("Y::");
        let before = if before == "-" { "" } else { before };
        let after = if after == "-" { "" } else { after };
        let components = |q: &str| {
            q.split("::").filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>()
        };
        let old = components(before);
        let new = components(after);
        let rooted = after.starts_with("::");
        let mut shared = old.iter().rev().zip(new.iter().rev()).take_while(|(a, b)| a == b).count();
        if before.starts_with("::") && !rooted && shared == old.len() && shared == new.len() {
            // A zero-component replacement is identity and preserves a
            // written root, so re-spell the first named component.
            shared = shared.saturating_sub(1);
        }
        let removed = old.len() - shared;
        let added: Vec<_> = new[..new.len() - shared].iter().map(String::as_str).collect();
        let marker = "/* qualifier */ ";
        let first = src.find(marker).unwrap() + marker.len();
        assert!(src[first..].starts_with(before), "{label}");
        let terminal = first + before.len();
        let prefix = (shared != 0).then(|| {
            let leading_root = usize::from(before.starts_with("::")) * 2;
            first + leading_root + old[..removed].iter().map(|s| s.len() + 2).sum::<usize>()
        });
        let query = |fe: &FrontEnd<'_, '_>, _: &Path, _: &[String]| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let target = if added.is_empty() { fe.ast.tu } else { ns(fe.ast, &added) };
            prefix
                .into_iter()
                .chain([terminal])
                .map(|offset| {
                    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
                    let id = fe
                        .ast
                        .written_refs
                        .iter()
                        .find_map(|(id, r)| {
                            (r.range.lo == loc || fe.ast.written_refs.tilde(id) == Some(loc))
                                .then_some(id)
                        })
                        .unwrap_or_else(|| panic!("missing row in {label} at {offset}\n{src}"));
                    respell_admissible(
                        &session,
                        id,
                        u8::try_from(removed).unwrap(),
                        NsRef::Real(target),
                        rooted,
                    )
                    .map(|path| {
                        path.into_iter().map(|s| s.as_str(fe.ast.symbols()).to_owned()).collect()
                    })
                })
                .collect::<Vec<_>>()
        };
        let edited = parse(src, query);
        if label.starts_with("wp4512/") {
            let scratch = Scratch::new();
            let path = scratch.write("test.cpp", src);
            assert_eq!(parse_at_compat(&path, src, 19, query), edited, "{label}");
        }
        if edited.len() == 2 && edited[0].is_ok() != edited[1].is_ok() {
            disagreed.push((label, edited.clone()));
        }
        check_matrix_refusal(label, &edited);
        for result in edited {
            if label.starts_with("wp4532/") || label.starts_with("wp4580/") {
                check_namespace_ownership_matrix_case(label, verdict, &result);
            }
            if verdict == "stable" {
                match result {
                    Ok(parts) => {
                        assert_eq!(
                            parts.len(),
                            added.len(),
                            "{label}: incorrect replacement length"
                        );
                        accepted += 1;
                    }
                    Err(r) => *conservative.entry(format!("{r:?}")).or_insert(0) += 1,
                }
            } else if result.is_ok() {
                unsound.push((label, verdict));
            }
        }
    }
    eprintln!("{accepted} stable queries, conservative refusals {conservative:?}");
    assert!(unsound.is_empty(), "unsound certifications: {unsound:#?}");
    assert!(accepted >= 318, "only {accepted} valid edits certified");
    assert!(disagreed.is_empty(), "prefix and terminal disagreed: {disagreed:#?}");
}

fn check_namespace_ownership_matrix_case(
    label: &str,
    verdict: &str,
    result: &Result<Vec<String>, RequalReason>,
) {
    // A single variable-template redeclaration can appear safe. The
    // mixed-redeclaration cases show why it needs the direct owner.
    let inline_parent_var = label.starts_with("wp4532/vt-extern-") && !label.ends_with("/::N::I::");
    if verdict == "stable" && !inline_parent_var {
        assert!(result.is_ok(), "{label}: stable edit refused: {result:?}");
    } else {
        let reason =
            if label.starts_with("wp4532/deduction-guide/") || label == "wp4580/opaque-enum" {
                RequalReason::DeclaratorId
            } else {
                RequalReason::GccPortability
            };
        assert_eq!(result, &Err(reason), "{label}");
    }
}

#[test]
fn deduction_guide_heads_and_results_cannot_gain_qualifiers() {
    // [temp.deduct.guide]: the guide's name is a simple identifier.
    for guide in ["S(int) -> S<S<long>>;", "template<class U> S(U*) -> S<S<long>>;"] {
        let src = format!("namespace N {{ template<class T> struct S {{ S(T); }}; {guide} }}");
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let head =
                row(fe, src.find(guide).unwrap() + guide.find("S(").unwrap(), RefRole::Template);
            let result_at = src.find("S<S<long>>").unwrap();
            let result = row(fe, result_at, RefRole::Template);
            let argument = row(fe, result_at + "S<".len(), RefRole::Template);
            assert_eq!(
                respell_admissible(&session, head, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );
            let target = NsRef::Real(ns(ast, &["N"]));
            for rooted in [false, true] {
                for id in [head, result] {
                    assert_eq!(
                        requal_admissible(&session, id, target, rooted),
                        Err(RequalReason::DeclaratorId),
                        "{guide}, rooted={rooted}"
                    );
                }
                assert_eq!(
                    requal_admissible(&session, argument, target, rooted),
                    Ok(vec![ast.symbols().intern("N")]),
                    "{guide}, rooted={rooted}"
                );
            }
        });
    }
}

fn check_matrix_refusal(label: &str, edited: &[Result<Vec<String>, RequalReason>]) {
    match label {
        "wp4512/member-definition-prefix"
        | "wp4512/member-conversion-prefix"
        | "wp4512/member-template-prefix"
        | "wp4512/member-class-template-prefix"
        | "wp4512/member-definition-prefix-unroot"
        | "wp4512/member-ctor-prefix"
        | "wp4512/member-dtor-prefix"
        | "wp4512/member-friend-prefix"
        | "wp4512/member-class-definition-prefix" => {
            assert_eq!(edited, [Ok(vec!["N".to_owned()]), Ok(vec!["N".to_owned()])], "{label}");
        }
        "wp4512/operator-definition-prefix"
        | "wp4512/literal-operator-prefix"
        | "wp4512/member-definition-prefix-root"
        | "wp4512/member-definition-prefix-remove"
        | "wp4512/member-operator-prefix"
        | "wp4512/nested-member-prefix"
        | "wp4512/static-member-prefix" => assert_eq!(edited, [Ok(vec![]), Ok(vec![])], "{label}"),
        "wp4512/operator-definition-prefix-unroot" | "wp4512/enum-own-namespace" => {
            assert_eq!(edited, [Ok(vec!["N".to_owned()])], "{label}");
        }
        "wp4512/member-operator-prefix-glues" => {
            assert_eq!(
                edited,
                [Err(RequalReason::QualifierGlues), Err(RequalReason::QualifierGlues)]
            );
        }
        "wp4512/member-class-root-disallowed" => {
            assert_eq!(
                edited,
                [Err(RequalReason::GccPortability), Err(RequalReason::GccPortability)]
            );
        }
        "wp4512/member-definition-different-class"
        | "wp4512/operator-definition-different-namespace" => {
            assert!(edited.iter().all(Result::is_err), "{label}: {edited:?}");
        }
        "wp4512/scoped-enum-inline-parent"
        | "wp4512/unscoped-enum-inline-parent"
        | "wp4512/global-enum-inline-parent"
        | "wp4512/enum-first-inline-parent"
        | "wp4512/enum-second-inline-parent"
        | "wp4512/enum-inline-parent-in-nested-opening" => {
            assert_eq!(edited, [Err(RequalReason::QualifierUnstable)], "{label}");
        }
        "wp4512/reopen-through-inline" | "wp4512/reopen-within-outer" => {
            assert_eq!(edited, [Err(RequalReason::NoEvidence)]);
        }
        "wp4512/nonmember-friend-removes-qualification" => {
            assert_eq!(edited, [Err(RequalReason::QualifierUnstable)]);
        }
        "wp4512/friend-template-inline-parent" | "wp4512/friend-template-rooted-inline-parent" => {
            assert_eq!(edited, [Err(RequalReason::GccPortability)]);
        }
        "wp4512/reopen-direct-child" => assert_eq!(edited, [Ok(vec![])]),
        _ => {}
    }
}

#[test]
fn deduction_guide_result_after_a_macro_arrow_lacks_qualifier_evidence() {
    let src = "#define RESULT() ->\n\
               namespace N { template<class T> struct S { S(int); }; S(int) RESULT() S<long>; }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let result = row(fe, src.find("S<long>").unwrap(), RefRole::Template);
        let target = NsRef::Real(ns(ast, &["N"]));
        assert_eq!(
            requal_admissible(&session, result, target, false),
            Err(RequalReason::NoEvidence)
        );
    });
}

#[test]
fn member_declarator_checks_its_first_class_at_either_suffix() {
    let src = concat!(
        "namespace N { struct A; struct A { struct B { void f(); }; }; }\n",
        "void N::A::B::f() {}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let start = src.find("N::A").unwrap();
        let a = row(fe, start + "N::".len(), RefRole::Nns);
        let b = row(fe, start + "N::A::".len(), RefRole::Nns);
        let f = row(fe, start + "N::A::B::".len(), RefRole::Redecl);
        let tu = NsRef::Real(ast.tu);
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let n = NsRef::Real(ns(ast, &["N"]));
        for id in [a, b, f] {
            assert_eq!(respell_admissible(&session, id, 0, tu, true), Ok(vec![]));
            assert_eq!(
                respell_admissible(&session, id, 2, n, true),
                Err(RequalReason::UnsupportedForm)
            );
        }

        let class = ast.written_refs.get(a).entity.unwrap();
        let def = ast.definition(class).unwrap();
        let cf = NsCounterfactual { remove: &[(n, def)], ..NsCounterfactual::NONE };
        let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        for id in [a, b, f] {
            assert_eq!(
                respell_admissible(&session, id, 0, tu, true),
                Err(RequalReason::NoEvidence)
            );
        }
    });
}

#[test]
fn block_scope_declarator_ids_cannot_gain_qualifiers() {
    let src = concat!(
        "void f(int);\n",
        "template<class T> void block(T) { void f(int); }\n",
        "int local(double);\n",
        "extern int vv;\n",
        "void other() { int local(double); extern int vv; }\n",
        "namespace N { void f(int); void use2() { void f(int); } }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let tu = NsRef::Real(ast.tu);
        let offsets = [
            src.find("{ void f").unwrap() + "{ void ".len(),
            src.find("{ int local").unwrap() + "{ int ".len(),
            src.find("vv; }").unwrap(),
            src.rfind("{ void f").unwrap() + "{ void ".len(),
        ];
        for at in offsets {
            let id = row(fe, at, RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, id, 0, tu, true),
                Err(RequalReason::DeclaratorId)
            );
        }
    });
}

#[test]
fn member_template_suffix_uses_its_dependent_class_owner() {
    let src = concat!(
        "namespace N { namespace Y { struct X {}; }\n",
        "template<class T> struct A { template<class U> void f(U, Y::X); }; }\n",
        "template<class T> template<class U> void N::A<T>::f(U, Y::X) {}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("Y::X").unwrap();
        let target = NsRef::Real(ns(ast, &["N"]));
        for id in [row(fe, at, RefRole::Nns), row(fe, at + 3, RefRole::Type)] {
            assert_eq!(
                respell_admissible(&session, id, 0, target, true),
                Ok(vec![ast.symbols().intern("N")])
            );
        }
    });
}

#[test]
fn every_using_declarator_requires_a_nested_name_specifier() {
    let src = concat!(
        "namespace lib { struct Widget {}; int count; int other; }\n",
        "using lib::Widget, lib::count;\n",
        "namespace Z { using lib::Widget, lib::count, lib::other; }\n",
        "template<class T> void use(T) { using lib::other; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (at, _) in src.match_indices("lib::") {
            let id = row(fe, at + "lib::".len(), RefRole::UsingDecl);
            assert!(respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false).is_err());
        }
    });
}

#[test]
fn template_heads_shadow_qualifiers_at_out_of_line_declarations() {
    let src = concat!(
        "namespace N { namespace Y { struct X {}; } namespace I {\n",
        "template<class Q> struct A { N::Y::X g(); template<class U> N::Y::X h(U); };\n",
        "template<class Y, class T> struct PS; }\n",
        "template<class Y> N::Y::X I::A<Y>::g() { return {}; }\n",
        "template<class Y> template<class U> N::Y::X I::A<Y>::h(U) { return {}; }\n",
        "template<class Y> struct I::PS<Y, N::Y::X> {}; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (at, _) in src.match_indices("N::Y::X").skip(2) {
            let prefix = row(fe, at + 3, RefRole::Nns);
            let terminal = row(fe, at + 6, RefRole::Type);
            for id in [prefix, terminal] {
                assert_eq!(
                    respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable)
                );
            }
        }
    });
}

#[test]
fn written_heads_shadow_in_parameters_initializers_and_unqualified_partials() {
    let src = concat!(
        "namespace N { namespace Y { struct X {}; constexpr int n = 1; }
",
        "namespace I { template<class Q> struct A {
",
        "  void k(N::Y::X); static const int c;
",
        "  template<class R> struct B { template<class S> void f(S, N::Y::X); }; };
",
        "}
",
        "template<class Y> void I::A<Y>::k(/* site */ N::Y::X) {}
",
        "template<class Y> const int I::A<Y>::c = /* site */ N::Y::n;
",
        "template<class Y> template<class U> template<class V>
",
        "  void I::A<Y>::B<U>::f(V, /* site */ N::Y::X) {}
",
        "template<class T, class U> struct PS;
",
        "template<class Y> struct PS<Y, /* site */ N::Y::X> {};
",
        "struct C { template<class T, class U> struct PS;
",
        "  template<class Y> struct PS<Y, /* site */ N::Y::X> {}; };
",
        "template<class T, class U> constexpr int v = 0;
",
        "template<class Y> constexpr int v<Y, /* site */ N::Y::X> = 1;
",
        "}
",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        for (at, _) in src.match_indices("/* site */ ") {
            let at = at + "/* site */ N::".len();
            for id in [
                row(fe, at, RefRole::Nns),
                row(
                    fe,
                    at + 3,
                    if src.as_bytes()[at + 3] == b'n' { RefRole::Expr } else { RefRole::Type },
                ),
            ] {
                assert_eq!(
                    respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "{at}"
                );
            }
        }
    });
}

#[test]
fn out_of_line_redeclaration_uses_its_own_parameter_name() {
    let src = concat!(
        "namespace N { namespace Y { struct X {}; }
",
        "  template<class Y> struct A { N::Y::X f(); };
",
        "  template<class Q> N::Y::X A<Q>::f() { return {}; }
",
        "}
",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("N::Y::X").unwrap();
        for id in [row(fe, at + 3, RefRole::Nns), row(fe, at + 6, RefRole::Type)] {
            assert_eq!(respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false), Ok(vec![]));
        }
    });
}

#[test]
fn qualified_function_definition_distinguishes_explicit_specialization() {
    let src = concat!(
        "namespace N { template<class T> int f(T);
",
        "  template<> int f<int>(int) { return 1; }
",
        "  int g(double); int g(double) { return 2; } }
",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(ast, &["N"]));
        let specialization = row(fe, src.find("f<int>").unwrap(), RefRole::SpecTarget);
        let definition = row(fe, src.rfind("g(double)").unwrap(), RefRole::Redecl);
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(&session, specialization, 0, target, rooted),
                Ok(vec![ast.symbols().intern("N")])
            );
            assert_eq!(
                respell_admissible(&session, definition, 0, target, rooted),
                Err(RequalReason::GccPortability)
            );
        }
    });
}

#[test]
fn qualified_definition_can_name_an_inline_parent() {
    let src = "namespace N { inline namespace I { void f(); } void N::f() {} }";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.find("N::f").unwrap();
        for id in [row(fe, at, RefRole::Nns), row(fe, at + 3, RefRole::Redecl)] {
            assert_eq!(respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false), Ok(vec![]));
            assert_eq!(respell_admissible(&session, id, 0, NsRef::Real(ast.tu), true), Ok(vec![]));
        }
    });
}

/// [namespace.memdef], [dcl.meaning]: GCC can take an inline parent's
/// qualifier on a function template definition as a distinct template.
#[test]
fn qualified_function_template_definition_requires_its_own_namespace() {
    for (src, written, owner, first_parent) in [
        (
            "namespace N { inline namespace I { template<class T> int g(T); } \
             template<class T> int I::g(T) { return 1; } }",
            "I::",
            &["N", "I"][..],
            1,
        ),
        (
            "namespace N { inline namespace I { template<class T> int g(T); } } \
             template<class T> int ::N::I::g(T) { return 1; }",
            "::N::I::",
            &["N", "I"],
            1,
        ),
        (
            "namespace N::M { inline namespace I { int g(auto); } \
             int I::g(auto) { return 1; } }",
            "I::",
            &["N", "M", "I"],
            2,
        ),
        (
            "namespace N { inline namespace I { inline namespace J { \
             template<class T> int g(T); } } template<class T> int I::J::g(T) { return 1; } }",
            "I::J::",
            &["N", "I", "J"],
            1,
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let start = src.find(&format!("{written}g(")).unwrap();
            let parts = u8::try_from(written.trim_matches(':').split("::").count()).unwrap();
            let id = row(fe, start + written.len(), RefRole::Redecl);
            for n in first_parent..owner.len() {
                let parent = NsRef::Real(ns(ast, &owner[..n]));
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, id, parts, parent, rooted),
                        Err(RequalReason::GccPortability),
                        "{src}, {:?}, rooted={rooted}",
                        &owner[..n],
                    );
                }
            }
            assert_eq!(
                respell_admissible(&session, id, parts, NsRef::Real(ns(ast, owner)), true),
                Ok(owner.iter().map(|part| ast.symbols().intern(part)).collect()),
                "{src}",
            );
        });
    }
}

#[test]
fn qualified_variable_template_definition_in_an_inline_set_requires_its_own_namespace() {
    for (src, written, owner, first_parent) in [
        (
            "namespace N { inline namespace I { template<class T> extern int vt; } \
             template<class T> int I::vt = 3; }",
            "I::",
            &["N", "I"][..],
            1,
        ),
        (
            "namespace N::M { inline namespace I { template<class T> extern int vt; } \
             template<class T> int I::vt; }",
            "I::",
            &["N", "M", "I"],
            2,
        ),
        (
            "namespace N { inline namespace I { inline namespace J { \
             template<class T> extern int vt; } } template<class T> int I::J::vt = 3; }",
            "I::J::",
            &["N", "I", "J"],
            1,
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let start = src.find(&format!("{written}vt")).unwrap();
            let parts = u8::try_from(written.trim_matches(':').split("::").count()).unwrap();
            let id = row(fe, start + written.len(), RefRole::Redecl);
            for n in first_parent..owner.len() {
                let parent = NsRef::Real(ns(ast, &owner[..n]));
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, id, parts, parent, rooted),
                        Err(RequalReason::GccPortability),
                        "{src}, {:?}, rooted={rooted}",
                        &owner[..n],
                    );
                }
            }
            assert_eq!(
                respell_admissible(&session, id, parts, NsRef::Real(ns(ast, owner)), true),
                Ok(owner.iter().map(|part| ast.symbols().intern(part)).collect()),
                "{src}",
            );
        });
    }
}

fn check_template_redeclaration(src: &str, name: &str) {
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let id = row(fe, src.find(&format!("I::{name}")).unwrap() + 3, RefRole::Redecl);
        for rooted in [false, true] {
            assert_eq!(
                respell_admissible(&session, id, 1, NsRef::Real(ns(ast, &["N"])), rooted),
                Err(RequalReason::GccPortability),
                "{src}, rooted={rooted}",
            );
            assert_eq!(
                respell_admissible(&session, id, 1, NsRef::Real(ns(ast, &["N", "I"])), rooted),
                Ok(["N", "I"].map(|p| ast.symbols().intern(p)).to_vec()),
                "{src}, rooted={rooted}",
            );
        }
    });
}

#[test]
fn variable_template_redeclarations_require_their_own_namespace() {
    for src in [
        "namespace N { inline namespace I { template<class T> extern int vt; } \
         template<class T> extern int I::vt; }",
        "namespace N { inline namespace I { template<class T> extern const int vt; } \
         template<class T> extern const int I::vt; \
         template<class T> constexpr int I::vt = 3; int use() { return N::vt<int>; } }",
        "namespace N { inline namespace I {} } \
         namespace N::I { template<class T> extern int vt; } \
         namespace N { template<class T> extern int I::vt; } \
         namespace N::I { template<class T> int vt = 3; } \
         int use() { return N::vt<int>; }",
    ] {
        check_template_redeclaration(src, "vt");
    }
}

#[test]
fn function_template_redeclarations_require_their_own_namespace() {
    check_template_redeclaration(
        "namespace N { inline namespace I { template<class T> int g(T); } \
         template<class T> int I::g(T); template<class T> int I::g(T) { return 3; } \
         int use() { return g(0); } }",
        "g",
    );
}

#[test]
fn gcc_portability_distinguishes_template_redeclarations() {
    for (src, site, portable) in [
        (
            "namespace N { inline namespace I { extern int v; } \
             extern int I::v; int I::v = 3; int use() { return v; } }",
            "I::v;",
            true,
        ),
        (
            "namespace N { template<class T> int g(T); template<class T> int N::g(T); \
             template<class T> int g(T) { return 3; } int use() { return g(0); } }",
            "N::g(T);",
            true,
        ),
        (
            "namespace N { template<class T> extern int vt; template<class T> extern int N::vt; \
             template<class T> int vt = 3; int use() { return vt<int>; } }",
            "N::vt;",
            false,
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, src.find(site).unwrap() + 3, RefRole::Redecl);
            let expected = if portable {
                Ok(vec![ast.symbols().intern("N")])
            } else {
                Err(RequalReason::GccPortability)
            };
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, id, 1, NsRef::Real(ns(ast, &["N"])), rooted),
                    expected,
                    "{src}, rooted={rooted}",
                );
            }
        });
    }
}

#[test]
fn friend_function_template_requires_its_own_namespace() {
    for (src, written, owner, first_parent) in [
        (
            "namespace N { inline namespace I { template<class T> int g(T); \
             struct C { private: static constexpr int secret = 3; template<class T> friend int g(T); }; \
             template<class T> int g(T) { return C::secret; } } int f() { return I::g(0); } }",
            "",
            &["N", "I"][..],
            1,
        ),
        (
            "namespace N { inline namespace I { template<class T> int g(T); } } \
             struct C { private: static constexpr int secret = 3; template<class T> friend int ::N::I::g(T); }; \
             template<class T> int N::I::g(T) { return C::secret; } int f() { return N::I::g(0); }",
            "::N::I::",
            &["N", "I"],
            1,
        ),
        (
            "namespace N::M { inline namespace I { template<class T> int g(T); } \
             struct C { private: static constexpr int secret = 3; template<class T> friend int I::g(T); }; \
             template<class T> int I::g(T) { return C::secret; } int f() { return I::g(0); } }",
            "I::",
            &["N", "M", "I"],
            2,
        ),
        (
            "namespace N { inline namespace I { inline namespace J { template<class T> int g(T); } } \
             struct C { private: static constexpr int secret = 3; template<class T> friend int I::J::g(T); }; \
             template<class T> int I::J::g(T) { return C::secret; } int f() { return I::J::g(0); } }",
            "I::J::",
            &["N", "I", "J"],
            1,
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(
                fe,
                src.find("friend int ").unwrap() + "friend int ".len() + written.len(),
                RefRole::Elaborated,
            );
            let parts = u8::try_from(
                written.matches("::").count() - usize::from(written.starts_with("::")),
            )
            .unwrap();
            for n in first_parent..owner.len() {
                let parent = NsRef::Real(ns(ast, &owner[..n]));
                for rooted in [false, true] {
                    assert_eq!(
                        respell_admissible(&session, id, parts, parent, rooted),
                        Err(RequalReason::GccPortability),
                        "{src}, {:?}, rooted={rooted}",
                        &owner[..n],
                    );
                }
            }
            assert_eq!(
                respell_admissible(&session, id, parts, NsRef::Real(ns(ast, owner)), true),
                Ok(owner.iter().map(|part| ast.symbols().intern(part)).collect()),
                "{src}",
            );
        });
    }
}

#[test]
fn non_template_friends_and_friend_specializations_can_name_an_inline_parent() {
    for src in [
        "namespace N { inline namespace I { int g(int); } \
         struct C { private: static constexpr int secret = 3; friend int I::g(int); }; \
         int I::g(int) { return C::secret; } int f() { return I::g(0); } }",
        "namespace N { inline namespace I { template<class T> int g(T); } \
         struct C { private: static constexpr int secret = 3; friend int I::g<int>(int); }; \
         template<> int I::g<int>(int) { return C::secret; } int f() { return I::g(0); } }",
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(
                fe,
                src.find("friend int I::g").unwrap() + "friend int I::".len(),
                RefRole::Elaborated,
            );
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, id, 1, NsRef::Real(ns(ast, &["N"])), rooted),
                    Ok(vec![ast.symbols().intern("N")]),
                    "{src}, rooted={rooted}",
                );
            }
        });
    }
}

#[test]
fn variable_template_directives_at_global_scope_can_name_the_inline_parent() {
    for directive in [
        "template<> int ::N::I::vt<int> = 3;",
        "template<class T> int ::N::I::vt<T*> = 3;",
        "template int ::N::I::vt<int>;",
    ] {
        let src = format!(
            "namespace N {{ inline namespace I {{ template<class T> int vt = 0; }} }} {directive}"
        );
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, src.find("vt<").unwrap(), RefRole::SpecTarget);
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, id, 2, NsRef::Real(ns(ast, &["N"])), rooted),
                    Ok(vec![ast.symbols().intern("N")]),
                    "{src}, rooted={rooted}",
                );
            }
        });
    }
}

#[test]
fn inline_parent_portability_applies_to_kept_qualifier_rows() {
    for (src, name, role) in [
        (
            "namespace N { inline namespace I { template<class T> extern int vt; } \
             template<class T> int N::vt = 3; }",
            "vt",
            RefRole::Redecl,
        ),
        (
            "namespace N { inline namespace I { template<class T> int g(T); } \
             struct C { private: static constexpr int secret = 3; template<class T> friend int N::g(T); }; \
             template<class T> int I::g(T) { return C::secret; } int f() { return I::g(0); } }",
            "g",
            RefRole::Elaborated,
        ),
    ] {
        parse(src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let offset = src.find(&format!("N::{name}")).unwrap();
            for id in [row(fe, offset, RefRole::Nns), row(fe, offset + 3, role)] {
                assert_eq!(
                    respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::GccPortability),
                    "{src}",
                );
            }
        });
    }
}

#[test]
fn qualified_specialization_definition_in_nested_namespace() {
    for written in ["", "N::M::", "::N::M::"] {
        let src = format!(
            "namespace N::M {{ template<class T> int mf(T); \
             template<> int {written}mf<long>(long) {{ return 1; }} }}"
        );
        parse(&src, |fe, _, _| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let target = NsRef::Real(ns(ast, &["N", "M"]));
            let id = row(fe, src.find("mf<long>").unwrap(), RefRole::SpecTarget);
            let replaced = if written.is_empty() { 0 } else { 2 };
            for rooted in [false, true] {
                assert_eq!(
                    respell_admissible(&session, id, replaced, target, rooted),
                    Ok(["N", "M"].map(|name| ast.symbols().intern(name)).to_vec()),
                    "{written:?}, {rooted}"
                );
            }
        });
    }
}

#[test]
fn using_enum_can_lose_its_qualifier() {
    let src = "namespace N { enum E { a }; using enum N::E; }
";
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let id = row(fe, src.rfind("E;").unwrap(), RefRole::UsingDecl);
        assert_eq!(respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false), Ok(vec![]));
    });
}

#[test]
fn using_declarator_keeps_template_id_qualifier_after_a_prefix_edit() {
    let src = concat!(
        "namespace lib { struct B1 {}; template<class> struct TB {};
",
        "  struct D : B1, TB<int> { using lib::B1::B1, lib::TB<int>::TB; }; }
",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let id = row(fe, src.rfind("TB<int>::TB").unwrap(), RefRole::Nns);
        let edited = respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false);
        assert_eq!(edited, Ok(vec![]));
    });
}

#[test]
fn rooting_must_not_hide_disagreement_about_the_original_friend() {
    let src = concat!(
        "namespace N { namespace Y { using X = int; } void f(int); void f(long); }\n",
        "namespace M { namespace Y { using X = long; }\n",
        "  struct Friend { friend void N::f(Y::X); }; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("Y::X").unwrap();
        let prefix = row(fe, at, RefRole::Nns);
        let terminal = row(fe, at + 3, RefRole::Type);
        for target in [&["N"][..], &["M"][..]] {
            assert_eq!(
                respell_admissible(&session, prefix, 0, NsRef::Real(ns(ast, target)), true),
                Err(RequalReason::QualifierUnstable)
            );
        }
        for target in [&["N", "Y"][..], &["M", "Y"][..]] {
            assert_eq!(
                respell_admissible(&session, terminal, 1, NsRef::Real(ns(ast, target)), true),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });
}

#[test]
fn qualified_friend_template_uses_the_class_named_as_written() {
    let src = concat!(
        "namespace N { namespace Y { using X = int; }\n",
        "  struct Owner { template<class U> void f(U, Y::X); }; }\n",
        "namespace M { namespace Y { using X = long; }\n",
        "  template<class T> struct Friend {\n",
        "    template<class U> friend void N::Owner::f(U, ::N::Y::X); }; }\n",
        "template struct M::Friend<int>;\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("::N::Y::X").unwrap();
        for (offset, role) in [(5, RefRole::Nns), (8, RefRole::Type)] {
            let id = row(fe, at + offset, role);
            assert_eq!(respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false), Ok(vec![]));
        }
    });
}

#[test]
fn template_parameter_can_shadow_the_lexical_qualifier() {
    let src = concat!(
        "namespace N { namespace Y { struct X {}; }\n",
        "  template<class Y> ::N::Y::X f(); }\n",
        "namespace Y = ::N::Y;\n",
        "template<class Y> ::N::Y::X N::f() { return {}; }\n",
    );
    // The template parameter has no member X for this use. Without the
    // guard, a shorter spelling gets certified through the global alias.
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let at = src.rfind("::N::Y::X").unwrap();
        for (offset, role) in [(5, RefRole::Nns), (8, RefRole::Type)] {
            let id = row(fe, at + offset, role);
            assert_eq!(
                respell_admissible(&session, id, 1, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable)
            );
        }
    });
}

#[test]
fn operator_declarator_respelling_preserves_the_complete_lookup() {
    // [basic.lookup.qual], [namespace.memdef], [over.oper].
    let scratch = Scratch::new();
    std::fs::create_dir(scratch.0.join("dep")).unwrap();
    scratch.write(
        "dep/lookup.h",
        concat!(
            "namespace legacy::detail {\n",
            "#if 1\ninline int fixed() { return 0; }\n#endif\n",
            "}\nusing namespace legacy;\nusing namespace detail;\n",
        ),
    );
    let src = concat!(
        "#include \"dep/lookup.h\"\n",
        "namespace legacy::detail {\n",
        "  struct Number { int n; };\n",
        "  inline Number &operator+=(Number &a, int b) { a.n -= b; return a; }\n",
        "  Number &operator+=(Number &, long);\n",
        "  int hash_value(Number);\n",
        "}\n",
        "Number &detail::operator+=(Number &a, long b) { a.n += int(b); return a; }\n",
        "int detail::hash_value(Number a) { return a.n; }\n",
    );
    let input = scratch.write("test.cpp", src);
    let replacement = parse_at(&input, src, |fe, _, _| {
        let ast = fe.ast;
        let detail = NsRef::Real(ns(ast, &["legacy", "detail"]));
        let start = src.rfind("detail::operator+=").unwrap();
        let terminal = row(fe, start + "detail::".len(), RefRole::Redecl);
        let refs = &ast.written_refs;
        let routes = refs.routes(terminal);
        assert_eq!(routes.len(), 2);
        let selected = refs.get(terminal).entity.unwrap();
        let other =
            routes.iter().find(|r| ast.first(r.found) != ast.first(selected)).unwrap().found;
        let unchanged =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let path = respell_admissible(&unchanged, terminal, 1, detail, true).unwrap();
        assert_eq!(spell(ast, &path, true), "::legacy::detail::");

        // Removing a distinct sibling overload keeps the matched declarator
        // (`[dcl.meaning]/1`, WP-5202), whereas removing the matched
        // declaration itself still refuses with `QualifierUnstable`.
        let drop_sibling =
            NsCounterfactual { remove: &[(detail, other)], ..NsCounterfactual::NONE };
        let edited = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &drop_sibling);
        assert_eq!(respell_admissible(&edited, terminal, 1, detail, true), Ok(path.clone()));
        let drop_selected =
            NsCounterfactual { remove: &[(detail, selected)], ..NsCounterfactual::NONE };
        let missing = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &drop_selected);
        assert_eq!(
            respell_admissible(&missing, terminal, 1, detail, true),
            Err(RequalReason::QualifierUnstable)
        );
        src.replacen("detail::operator+=", &format!("{}operator+=", spell(ast, &path, true)), 1)
    });
    parse_at(&scratch.write("edited.cpp", &replacement), &replacement, |_, _, _| {});
}

#[test]
fn conversion_declarator_respelling_preserves_the_written_class_and_type() {
    // [class.conv.fct], [basic.lookup.qual].
    let src = concat!(
        "namespace outer { namespace provider { namespace detail {\n",
        "  using Result = unsigned long;\n",
        "  struct T { operator Result() const; operator Result(); operator int() const; };\n",
        "} } using namespace provider; }\n",
        "namespace other { struct T { operator unsigned long() const; }; }\n",
        "outer::detail::T::operator outer::detail::Result() const { return 1; }\n",
    );
    let replacement = parse(src, |fe, _, _| {
        let ast = fe.ast;
        let at = src.rfind("operator outer::detail::Result").unwrap();
        let terminal = row(fe, at, RefRole::Redecl);
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let owner_decl = ns(ast, &["outer", "provider", "detail"]);
        let owner = NsRef::Real(owner_decl);
        let path = respell_admissible(&session, terminal, 2, owner, true).unwrap();
        assert_eq!(spell(ast, &path, true), "::outer::provider::detail::");
        assert_eq!(
            respell_admissible(&session, terminal, 3, owner, true),
            Err(RequalReason::UnsupportedForm)
        );
        let other = NsRef::Real(ns(ast, &["other"]));
        assert_eq!(
            respell_admissible(&session, terminal, 2, other, true),
            Err(RequalReason::QualifierUnstable)
        );
        let alias = lookup(ast, owner_decl, "Result");
        let cf = NsCounterfactual { remove: &[(owner, alias)], ..NsCounterfactual::NONE };
        let edited = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        assert_eq!(
            respell_admissible(&edited, terminal, 2, owner, true),
            Err(RequalReason::ConversionTypeLookup)
        );
        src.replace("outer::detail::T::operator", "::outer::provider::detail::T::operator")
    });
    parse(&replacement, |_, _, _| {});
}

#[test]
fn operator_declarator_respelling_refuses_trivia_and_expansion() {
    // [lex.phases], [over.oper]. The whole operator-function-id is retained.
    let src = concat!(
        "namespace N { struct T {}; T &operator+=(T &, int); T &operator-=(T &, int); }\n",
        "#define SUBTRACT -=\n",
        "N::T &N::operator /* keep */ +=(T &a, int) { return a; }\n",
        "N::T &N::operator SUBTRACT(T &a, int) { return a; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let target = NsRef::Real(ns(ast, &["N"]));
        for (spelling, reason) in [
            ("operator /* keep */", RequalReason::TriviaInExtent),
            ("operator SUBTRACT", RequalReason::InsideMacroInvocation),
        ] {
            let terminal = row(fe, src.rfind(spelling).unwrap(), RefRole::Redecl);
            assert_eq!(respell_admissible(&session, terminal, 1, target, true), Err(reason));
        }
    });
}

#[test]
fn literal_operator_declarator_respelling_uses_the_suffix_lookup() {
    // [over.literal], [basic.lookup.qual].
    let src = concat!(
        "namespace N {\n",
        "  long double operator\"\"_probe(long double);\n",
        "  unsigned long long operator\"\"_probe(unsigned long long);\n",
        "}\n",
        "long double N::operator\"\"_probe(long double x) { return x; }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        let terminal = row(fe, src.rfind("operator\"\"_probe").unwrap(), RefRole::Redecl);
        assert_eq!(ast.written_refs.routes(terminal).len(), 2);
        let target = NsRef::Real(ns(ast, &["N"]));
        let path = respell_admissible(&session, terminal, 1, target, true).unwrap();
        assert_eq!(spell(ast, &path, true), "::N::");
    });
}

fn parse_member_declarators(src: &str, check: impl Fn(&FrontEnd<'_, '_>) + Sync) {
    let scratch = Scratch::new();
    let path = scratch.write("member.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| check(fe));
    }
}

#[test]
fn moved_member_declarator_has_exact_class_placement() {
    let src = concat!(
        "using StringRef = int;\n",
        "namespace legacy { struct X { StringRef get(); void nop(); }; }\n",
        "namespace mason { }\n",
        "using namespace legacy;\n",
        "StringRef X::get() { return 7; }\n",
        "void X::nop() {}\n",
        "namespace mason { }\n",
    );
    parse_member_declarators(src, |fe| {
        let ast = fe.ast;
        let legacy = ns(ast, &["legacy"]);
        let destination = ns(ast, &["mason"]);
        let class = lookup(ast, legacy, "X");
        let target = NsRef::Real(destination);
        let cf = NsCounterfactual {
            remove: &[(NsRef::Real(legacy), class)],
            add: &[(target, class)],
            ..NsCounterfactual::NONE
        };
        let paste = src.find("mason {").unwrap() + "mason {".len() + 1;
        let at = src.find("X::get").unwrap() + "X::".len();
        let id = row(fe, at, RefRole::Redecl);
        let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
        let places = [(class, base.with_offset(u32::try_from(paste).unwrap()))];
        let unknown = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
        assert_eq!(
            respell_admissible(&unknown, id, 0, target, false),
            Err(RequalReason::NoEvidence)
        );
        let late_at = src.rfind("mason { ").unwrap() + "mason { ".len();
        let late_paste = [(class, base.with_offset(u32::try_from(late_at).unwrap()))];
        let late =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &late_paste)
                .unwrap();
        assert_eq!(
            respell_admissible(&late, id, 0, target, false),
            Err(RequalReason::QualifierUnstable)
        );
        let session =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                .unwrap();
        let mason = ast.symbols().intern("mason");
        assert_eq!(respell_admissible(&session, id, 0, target, false), Ok(vec![mason]));
        assert_eq!(
            respell_admissible(&session, id, 0, target, true),
            Err(RequalReason::QualifierGlues)
        );
        for member_name in ["X::get", "X::nop"] {
            let at = src.find(member_name).unwrap();
            let id = row(fe, at + "X::".len(), RefRole::Redecl);
            for form in [
                MemberDeclaratorForm::Unrooted,
                MemberDeclaratorForm::ParenthesizedRooted,
                MemberDeclaratorForm::TrailingReturn,
            ] {
                let edit = respell_member_declarator_admissible(&session, id, 0, target, form)
                    .unwrap_or_else(|reason| panic!("{member_name} {form:?}: {reason:?}"));
                assert_eq!(edit.namespace_prefix, [mason]);
                let offset = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
                assert_eq!(
                    &src[offset(edit.declarator_id.lo)..offset(edit.declarator_id.hi)],
                    member_name,
                );
                if let Some((return_type, insert)) = edit.trailing_return {
                    assert_eq!(form, MemberDeclaratorForm::TrailingReturn);
                    assert_eq!(
                        &src[offset(return_type.lo)..offset(return_type.hi)],
                        if member_name == "X::get" { "StringRef" } else { "void" },
                    );
                    assert_eq!(&src[offset(insert) - 2..offset(insert)], "()");
                } else {
                    assert_ne!(form, MemberDeclaratorForm::TrailingReturn);
                }
            }
        }
    });
}

#[test]
fn moved_member_owner_can_use_a_fresh_namespace() {
    let src = concat!(
        "using StringRef = int;\n",
        "namespace legacy { struct X { StringRef get(); }; }\n",
        "using namespace legacy;\n",
        "StringRef X::get() { return 7; }\n",
    );
    parse_member_declarators(src, |fe| {
        let ast = fe.ast;
        let legacy = ns(ast, &["legacy"]);
        let class = lookup(ast, legacy, "X");
        let target = NsRef::New(0);
        let mason = ast.symbols().intern("mason");
        let cf = NsCounterfactual {
            new_ns: &[NewNs { parent: NsRef::Real(ast.tu), name: mason, inline: false }],
            remove: &[(NsRef::Real(legacy), class)],
            add: &[(target, class)],
            ..NsCounterfactual::NONE
        };
        let paste = src.find("using namespace").unwrap();
        let at = src.find("X::get").unwrap() + "X::".len();
        let id = row(fe, at, RefRole::Redecl);
        let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
        let places = [(class, base.with_offset(u32::try_from(paste).unwrap()))];
        let session =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                .unwrap();
        for form in [
            MemberDeclaratorForm::Unrooted,
            MemberDeclaratorForm::ParenthesizedRooted,
            MemberDeclaratorForm::TrailingReturn,
        ] {
            let edit = respell_member_declarator_admissible(&session, id, 0, target, form)
                .unwrap_or_else(|reason| panic!("{form:?}: {reason:?}"));
            assert_eq!(edit.namespace_prefix, [mason]);
        }
    });
}

#[test]
fn moved_member_owner_spelling_changes_with_shadowing() {
    // The first qualifier starts at the declarator's lexical namespace.
    // The trailing-return alias starts in the moved class.
    for (shadow_namespace, shadow_type) in [(false, false), (true, false), (false, true)] {
        let namespace_shadow = if shadow_namespace { "using namespace poison;" } else { "" };
        let class_shadow = if shadow_type { "using Result = long;" } else { "" };
        let src = format!(
            "using Result = int;\n\
             namespace poison {{ namespace mason {{ struct X {{ Result get(); }}; }} }}\n\
             namespace legacy {{ struct X {{ {class_shadow} ::Result get(); }}; }}\n\
             namespace mason {{ }}\n\
             using namespace legacy; {namespace_shadow}\n\
             Result X::get() {{ return 17; }}\n"
        );
        parse_member_declarators(&src, |fe| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let class = lookup(ast, legacy, "X");
            let target = NsRef::Real(ns(ast, &["mason"]));
            let cf = NsCounterfactual {
                remove: &[(NsRef::Real(legacy), class)],
                add: &[(target, class)],
                ..NsCounterfactual::NONE
            };
            let paste = src.rfind("mason { }").unwrap() + "mason { ".len();
            let at = src.rfind("X::get").unwrap() + "X::".len();
            let id = row(fe, at, RefRole::Redecl);
            let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
            let places = [(class, base.with_offset(u32::try_from(paste).unwrap()))];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let check = |form| {
                respell_member_declarator_admissible(&session, id, 0, target, form).map(|_| ())
            };
            assert_eq!(
                check(MemberDeclaratorForm::Unrooted),
                if shadow_namespace { Err(RequalReason::QualifierUnstable) } else { Ok(()) },
            );
            assert_eq!(check(MemberDeclaratorForm::ParenthesizedRooted), Ok(()));
            assert_eq!(
                check(MemberDeclaratorForm::TrailingReturn),
                if shadow_type { Err(RequalReason::TrailingReturnLookup) } else { Ok(()) },
            );
        });
    }
}

#[test]
fn moved_member_forms_keep_separate_source_boundaries() {
    for (returning, directive) in [("auto", ""), ("decltype(1)", ""), ("R", "#define R(...) short")]
    {
        let src = format!(
            "using R = int;\n\
             namespace legacy {{ struct X {{ {returning} get(); }}; }}\n\
             namespace mason {{ }}\n\
             using namespace legacy;\n{directive}\n\
             {returning} X::get() {{ return 7; }}\n"
        );
        parse_member_declarators(&src, |fe| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let class = lookup(ast, legacy, "X");
            let target = NsRef::Real(ns(ast, &["mason"]));
            let cf = NsCounterfactual {
                remove: &[(NsRef::Real(legacy), class)],
                add: &[(target, class)],
                ..NsCounterfactual::NONE
            };
            let paste = src.find("mason { }").unwrap() + "mason { ".len();
            let at = src.find("X::get").unwrap() + "X::".len();
            let id = row(fe, at, RefRole::Redecl);
            let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
            let places = [(class, base.with_offset(u32::try_from(paste).unwrap()))];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let check = |form| {
                respell_member_declarator_admissible(&session, id, 0, target, form).map(|_| ())
            };
            let can_expand = RequalReason::QualifierIsMacro(ast.symbols().intern("R"));
            assert_eq!(check(MemberDeclaratorForm::Unrooted), Ok(()));
            assert_eq!(
                check(MemberDeclaratorForm::ParenthesizedRooted),
                if directive.is_empty() { Ok(()) } else { Err(can_expand) },
            );
            assert_eq!(
                check(MemberDeclaratorForm::TrailingReturn),
                Err(if directive.is_empty() {
                    RequalReason::TrailingReturnForm
                } else {
                    can_expand
                }),
            );
        });
    }
}

#[test]
fn moved_member_unrooted_path_checks_enclosing_namespace_and_template_shadows() {
    let shadow = "namespace top { namespace site::mason {} }";
    for (outer, inner, parameter, stable) in [
        ("", "", "T", true),
        (shadow, "", "T", false),
        ("", shadow, "T", false),
        ("", "", "top", false),
    ] {
        let src = format!(
            "namespace top {{ {outer}\n\
             namespace site {{ {inner}\n\
             namespace legacy {{ template<class T> struct X {{ int get(); }}; }}\n\
             namespace mason {{ }}\n\
             using namespace legacy;\n\
             template<class {parameter}> int X<{parameter}>::get() {{ return 7; }}\n\
             }} }}\n"
        );
        parse_member_declarators(&src, |fe| {
            let ast = fe.ast;
            let legacy = ns(ast, &["top", "site", "legacy"]);
            let class = lookup(ast, legacy, "X");
            let target = NsRef::Real(ns(ast, &["top", "site", "mason"]));
            let cf = NsCounterfactual {
                remove: &[(NsRef::Real(legacy), class)],
                add: &[(target, class)],
                ..NsCounterfactual::NONE
            };
            let paste = src.find("mason { }").unwrap() + "mason { ".len();
            let at = src.rfind("::get").unwrap() + "::".len();
            let id = row(fe, at, RefRole::Redecl);
            let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
            let places = [(class, base.with_offset(u32::try_from(paste).unwrap()))];
            let session =
                RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                    .unwrap();
            let check = |form| {
                respell_member_declarator_admissible(&session, id, 0, target, form).map(|_| ())
            };
            assert_eq!(
                check(MemberDeclaratorForm::Unrooted),
                if stable { Ok(()) } else { Err(RequalReason::QualifierUnstable) }
            );
            assert_eq!(check(MemberDeclaratorForm::ParenthesizedRooted), Ok(()));
            assert_eq!(check(MemberDeclaratorForm::TrailingReturn), Ok(()));
        });
    }
}

#[test]
fn moved_template_and_nested_member_owner_spellings_use_inline_namespace_lookup() {
    let src = concat!(
        "namespace outer {\n",
        "namespace legacy {\n",
        "  template<class T> struct Box { struct Nested { int get(); }; };\n",
        "}\n",
        "namespace mason { inline namespace abi { } }\n",
        "using namespace legacy;\n",
        "template<class T> int Box<T>::Nested::get() { return 7; }\n",
        "}\n",
    );
    parse_member_declarators(src, |fe| {
        let ast = fe.ast;
        let legacy = ns(ast, &["outer", "legacy"]);
        let class_template = lookup(ast, legacy, "Box");
        let actual = NsRef::Real(ns(ast, &["outer", "mason", "abi"]));
        let target = NsRef::Real(ns(ast, &["outer", "mason"]));
        let cf = NsCounterfactual {
            remove: &[(NsRef::Real(legacy), class_template)],
            add: &[(actual, class_template)],
            ..NsCounterfactual::NONE
        };
        let paste = src.find("namespace abi {").unwrap() + "namespace abi { ".len();
        let at = src.find("Nested::get").unwrap() + "Nested::".len();
        let id = row(fe, at, RefRole::Redecl);
        let base = fe.sm.entry_bounds(ast.written_refs.get(id).range.lo).unwrap().0;
        let places = [(class_template, base.with_offset(u32::try_from(paste).unwrap()))];
        let session =
            RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &places)
                .unwrap();
        for form in [
            MemberDeclaratorForm::Unrooted,
            MemberDeclaratorForm::ParenthesizedRooted,
            MemberDeclaratorForm::TrailingReturn,
        ] {
            let edit = respell_member_declarator_admissible(&session, id, 0, target, form)
                .unwrap_or_else(|reason| panic!("{form:?}: {reason:?}"));
            assert_eq!(spell(ast, &edit.namespace_prefix, false), "outer::mason::");
        }
    });
}

#[test]
fn dtor_companion_rows_do_not_fork_requal_qualifier_chains() {
    let src = concat!(
        "namespace legacy::detail { struct Item { ~Item() {} }; }\n",
        "namespace legacy {\n",
        "  struct Wrapper {\n",
        "    detail::Item member;\n",
        "    void destroy() { member.detail::Item::~Item(); }\n",
        "  };\n",
        "}\n",
        "namespace qual_ns {\n",
        "  struct Node { ~Node() {} };\n",
        "  using NodeAlias = Node;\n",
        "}\n",
        "namespace scalar_ns { using ScalarAlias = int; }\n",
        "namespace fwd_ns {\n",
        "  class Buf;\n",
        "  template<class T> T as();\n",
        "  class Buf { public: ~Buf() {} };\n",
        "  void destroy_unqual() { as<Buf>().~Buf(); }\n",
        "}\n",
        "void f(qual_ns::Node *np, int *ip) {\n",
        "  np->qual_ns::Node::~NodeAlias();\n",
        "  ip->scalar_ns::ScalarAlias::~ScalarAlias();\n",
        "}\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let refs = &ast.written_refs;
        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

        // 1. Repro: member.detail::Item::~Item() — respelling `detail` works
        // and the companion `type 'Item'` is linked without forking.
        let detail_id = row(fe, src.find("detail::Item::~Item").unwrap(), RefRole::Nns);
        let item_nns = row(fe, src.find("Item::~Item").unwrap(), RefRole::Nns);
        let item_mem = row(fe, src.find("::~Item()").unwrap() + 3, RefRole::Member);
        let item_comp = row(fe, src.find("::~Item()").unwrap() + 3, RefRole::Type);
        assert_eq!(refs.dtor_primary(item_comp), Some(item_mem));
        assert_eq!(refs.dtor_companion(item_mem), Some(item_comp));
        // Non-forked successor check for `Item` NNS when skipping companions.
        let item_succs: Vec<WrittenRefId> = refs
            .iter()
            .filter(|&(id, r)| {
                !refs.is_dtor_companion(id)
                    && r.qualifier.link() == kiln_ast::written_refs::QualLink::Entry(item_nns)
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(item_succs, vec![item_mem]);
        let legacy_ns = NsRef::Real(ns(ast, &["legacy"]));
        let path = respell_admissible(&session, detail_id, 0, legacy_ns, true).unwrap();
        assert_eq!(spell(ast, &path, true), "::legacy::");
        assert_eq!(
            respell_admissible(&session, item_comp, 0, NsRef::Real(ast.tu), false),
            Err(RequalReason::NoNameToken)
        );

        // 2. Alias-qualified class dtor: np->qual_ns::Node::~NodeAlias().
        let qns_id = row(fe, src.find("qual_ns::Node::~NodeAlias").unwrap(), RefRole::Nns);
        let node_nns = row(fe, src.find("Node::~NodeAlias").unwrap(), RefRole::Nns);
        let alias_mem = row(fe, src.find("~NodeAlias").unwrap() + 1, RefRole::Member);
        let alias_comp = row(fe, src.find("~NodeAlias").unwrap() + 1, RefRole::Type);
        assert_eq!(refs.dtor_primary(alias_comp), Some(alias_mem));
        let qns_succs: Vec<WrittenRefId> = refs
            .iter()
            .filter(|&(id, r)| {
                !refs.is_dtor_companion(id)
                    && r.qualifier.link() == kiln_ast::written_refs::QualLink::Entry(qns_id)
            })
            .map(|(id, _)| id)
            .collect();
        assert_eq!(qns_succs, vec![node_nns]);
        let path = respell_admissible(&session, qns_id, 0, NsRef::Real(ast.tu), true).unwrap();
        assert_eq!(spell(ast, &path, true), "::");

        // 3. Genuine scalar pseudo-destructor: ip->scalar_ns::ScalarAlias::~ScalarAlias().
        let sns_id =
            row(fe, src.find("scalar_ns::ScalarAlias::~ScalarAlias").unwrap(), RefRole::Nns);
        let pseudo_tilde = row(fe, src.find("~ScalarAlias").unwrap() + 1, RefRole::Type);
        assert_eq!(refs.dtor_primary(pseudo_tilde), None);
        let path = respell_admissible(&session, sns_id, 0, NsRef::Real(ast.tu), true).unwrap();
        assert_eq!(spell(ast, &path, true), "::");

        // 4. Unqualified forward-declared class dtor: as<Buf>().~Buf().
        let buf_mem = row(fe, src.find(".~Buf()").unwrap() + 2, RefRole::Member);
        let buf_comp = row(fe, src.find(".~Buf()").unwrap() + 2, RefRole::Type);
        assert_eq!(refs.dtor_primary(buf_comp), Some(buf_mem));
        assert_eq!(refs.dtor_companion(buf_mem), Some(buf_comp));
        assert_eq!(
            requal_admissible(&session, buf_comp, NsRef::Real(ast.tu), false),
            Err(RequalReason::NoNameToken)
        );
    });
}

/// WP-4753 ([temp.explicit]/5): a no-effect explicit instantiation directive
/// following an explicit specialization keeps its own directive redeclaration
/// as `WrittenRefs::declared(id)` and must still be classified as
/// `QualifiedInstantiation` (not `QualifiedSpecialization`) in `requal` —
/// for both class (`expl_inst_dump_kind`) and function/variable
/// (`expl_inst_directive`) directives.
#[test]
fn no_effect_explicit_inst_after_spec_stays_qualified_instantiation() {
    let src = concat!(
        "namespace outer { inline namespace v1 {\n",
        "  template<class T> struct Box {};\n",
        "  template<> struct Box<int> {};\n",
        "  template struct outer::Box<int>;\n",
        "  template<class T> void fn(T) {}\n",
        "  template<> void fn<int>(int) {}\n",
        "  template void outer::fn<int>(int);\n",
        "} }\n",
    );
    parse(src, |fe, _, _| {
        let ast = fe.ast;
        let inst_box =
            row(fe, src.rfind("outer::Box").unwrap() + "outer::".len(), RefRole::SpecTarget);
        let d_box = ast.written_refs.declared(inst_box).expect("class directive redecl");
        assert_ne!(ast.first(d_box), d_box);
        assert!(ast.decls.get(d_box).misc().expl_inst_dump_kind().is_some());

        let inst_fn =
            row(fe, src.rfind("outer::fn").unwrap() + "outer::".len(), RefRole::SpecTarget);
        let d_fn = ast.written_refs.declared(inst_fn).expect("function directive redecl");
        assert_ne!(ast.first(d_fn), d_fn);
        assert!(ast.decls.get(d_fn).misc().expl_inst_directive());

        let session =
            RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
        assert_eq!(
            respell_admissible(&session, inst_box, 0, NsRef::Real(ast.tu), false),
            Err(RequalReason::QualifierUnstable)
        );
        assert_eq!(
            respell_admissible(&session, inst_fn, 0, NsRef::Real(ast.tu), false),
            Err(RequalReason::GccPortability)
        );
    });
}

mod macro_witness;
#[path = "ns_requal/member_declarators.rs"]
mod member_declarators;
#[path = "ns_requal/wp4726.rs"]
mod wp4726;
#[path = "ns_requal/wp4770.rs"]
mod wp4770;
#[path = "ns_requal/wp4775.rs"]
mod wp4775;
#[path = "ns_requal/wp4776.rs"]
mod wp4776;
#[path = "ns_requal/wp4777.rs"]
mod wp4777;
#[path = "ns_requal/wp4782.rs"]
mod wp4782;
#[path = "ns_requal/wp4784.rs"]
mod wp4784;
#[path = "ns_requal/wp4963.rs"]
mod wp4963;
#[path = "ns_requal/wp4968.rs"]
mod wp4968;
#[path = "ns_requal/wp4969.rs"]
mod wp4969;
#[path = "ns_requal/wp4973.rs"]
mod wp4973;
#[path = "ns_requal/wp4984.rs"]
mod wp4984;
#[path = "ns_requal/wp5025.rs"]
mod wp5025;
#[path = "ns_requal/wp5132.rs"]
mod wp5132;
#[path = "ns_requal/wp5135.rs"]
mod wp5135;
#[path = "ns_requal/wp5137.rs"]
mod wp5137;
#[path = "ns_requal/wp5163.rs"]
mod wp5163;
#[path = "ns_requal/wp5167.rs"]
mod wp5167;
#[path = "ns_requal/wp5174.rs"]
mod wp5174;
#[path = "ns_requal/wp5199.rs"]
mod wp5199;
#[path = "ns_requal/wp5200.rs"]
mod wp5200;
#[path = "ns_requal/wp5201.rs"]
mod wp5201;
#[path = "ns_requal/wp5202.rs"]
mod wp5202;
#[path = "ns_requal/wp5204.rs"]
mod wp5204;
#[path = "ns_requal/wp5230.rs"]
mod wp5230;
#[path = "ns_requal/wp5250.rs"]
mod wp5250;
#[path = "ns_requal/wp5379.rs"]
mod wp5379;
#[path = "ns_requal/wp5396.rs"]
mod wp5396;

#[path = "ns_requal/introductions.rs"]
mod introductions;

#[path = "ns_requal/wp5418.rs"]
mod wp5418;

#[path = "ns_requal/wp5503.rs"]
mod wp5503;

#[path = "ns_requal/wp5518.rs"]
mod wp5518;

#[path = "ns_requal/wp5520.rs"]
mod wp5520;

#[path = "ns_requal/wp5527.rs"]
mod wp5527;

#[path = "ns_requal/wp5543.rs"]
mod wp5543;

#[path = "ns_requal/wp5560.rs"]
mod wp5560;

#[path = "ns_requal/wp5580.rs"]
mod wp5580;

#[path = "ns_requal/wp5596.rs"]
mod wp5596;

#[path = "ns_requal/wp5997.rs"]
mod wp5997;

#[path = "ns_requal/wp6279.rs"]
mod wp6279;

#[path = "ns_requal/wp6602.rs"]
mod wp6602;
