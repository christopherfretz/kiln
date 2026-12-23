//! What a reflection value designates, as an identity a client compares
//! with written-reference rows (spec/ast.md §18.12.11, WP-5663;
//! [expr.reflect], [meta.reflection]).
//!
//! The sources declare the library intrinsics themselves
//! (`reflected_entity/meta.h`), so no `<meta>` header is needed. The
//! answers are compared with the row of the operand's own name (WP-5560,
//! §18.4.1) and with a control row, the same name written without `^^`.
#![forbid(unsafe_code)]

mod scratch;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use kiln_ast::consts::{PtrBase, Scalar};
use kiln_ast::decl::DeclKind;
use kiln_ast::dump::AstNames;
use kiln_ast::ids::{QualType, RawId, ReflectionId};
use kiln_ast::reflected_entity::{AnnotatedPlace, ReflectedEntity, ReflectedPart, TypeEntity};
use kiln_ast::types::{ArgView, PrintOptions, TypeView, print_type};
use kiln_ast::written_refs::{RefRole, WrittenRef};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{NamespaceRename, decl_identity_key};
use kiln_lex::{Interner, Std};
use kiln_parse::{ConstexprLimits, ParseOptions};
use kiln_pp::{PpOptions, Preprocessor};
use kiln_sema::target::Target;
use kiln_source::{FileId, SourceManager, WorkDir};
use scratch::scratch;

const META: &str = include_str!("reflected_entity/meta.h");
const TARGET: &str = "x86_64-unknown-linux-gnu";
const FLAGS: [&str; 3] = ["-std=c++26", "-freflection", "--target=x86_64-unknown-linux-gnu"];

/// Parses `source` in `dir` after `flags` with written references on.
fn run<T: Send>(
    dir: &Path,
    flags: &[&str],
    source: &str,
    errors: bool,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    std::fs::write(dir.join("meta.h"), META).unwrap();
    std::fs::write(dir.join("t.cpp"), source).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.working_directory = Some(dir.to_owned());
    opts.written_refs = true;
    let args: Vec<String> =
        FLAGS.iter().chain(&["-fsyntax-only"]).chain(flags).map(|s| (*s).to_owned()).collect();
    let args = [args, vec!["t.cpp".to_owned()]].concat();
    let r = run_front_end("kiln++", &args, opts, check).unwrap();
    assert_eq!(r.errors != 0, errors, "{:?}", r.first_error);
    r.value.expect("the front end ran")
}

/// Parses `meta.h`, `Gen` and `source`, without errors.
fn parse<T: Send>(name: &str, source: &str, check: impl FnOnce(&Unit<'_>) -> T + Send) -> T {
    let dir = scratch(name);
    let source = format!("{PRELUDE}{source}");
    run(&dir, &[], &source, false, |fe| {
        check(&Unit { ast: fe.ast, sm: fe.sm, source: &source, main: fe.main_file.unwrap() })
    })
}

const PRELUDE: &str = "#include \"meta.h\"\nusing namespace std::meta;\n\
    constexpr auto uc = access_context::unchecked();\ntemplate<info R> struct Gen { };\n";

struct Unit<'a> {
    ast: &'a Ast,
    sm: &'a SourceManager,
    source: &'a str,
    main: FileId,
}

/// The name of `d`, qualified, with a specialization's type arguments.
fn name(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_qualified_spec_name(d, &mut s);
    if let Some((_, spec)) = ast.spec_info(d) {
        let mut args = Vec::new();
        for a in ast.types.args(spec.args) {
            args.extend(match a.view() {
                ArgView::Pack(l) => ast.types.args(l).to_vec(),
                _ => vec![*a],
            });
        }
        let args: Vec<_> = args
            .iter()
            .map(|a| match a.view() {
                ArgView::Type(t) => print(ast, t),
                _ => "?".to_owned(),
            })
            .collect();
        s = format!("{s}<{}>", args.join(", "));
    }
    s
}

fn print(ast: &Ast, t: QualType) -> String {
    print_type(&ast.types, &AstNames::new(ast), t, PrintOptions::default())
}

/// The argument of the class template specialization `t` when it is one
/// reflection.
fn gen_arg(ast: &Ast, t: QualType) -> Option<ReflectionId> {
    let (_, spec) = ast.spec_info(ast.types.as_record(t)?)?;
    let [a] = ast.types.args(spec.args) else { return None };
    let ArgView::Value { value, .. } = a.view() else { return None };
    match ast.consts.scalar(value)? {
        Scalar::Reflection { id, .. } => Some(id),
        _ => None,
    }
}

/// The reflection in the type `Gen<...>` of variable `var`.
fn arg(ast: &Ast, var: &str) -> ReflectionId {
    let mut found = ast.decls.ids().filter_map(|d| {
        let n = ast.decls.get(d);
        let id = gen_arg(ast, n.ty().filter(|_| n.kind() == DeclKind::Var)?)?;
        (name(ast, d).rsplit("::").next() == Some(var)).then_some(id)
    });
    let id = found.next().unwrap_or_else(|| panic!("no variable {var}"));
    assert_eq!(found.next(), None, "two variables {var}");
    id
}

/// The answer for the argument of `var`.
fn of(ast: &Ast, var: &str) -> ReflectedEntity {
    ast.reflected_entity(arg(ast, var))
}

/// The declaration and template of an `Entity` answer.
fn entity(ast: &Ast, var: &str) -> (DeclId, Option<DeclId>) {
    match of(ast, var) {
        ReflectedEntity::Entity { entity, template } => (entity, template),
        other => panic!("{var}: {other:?}"),
    }
}

/// The type entity of a `Type` answer.
fn type_of(ast: &Ast, var: &str) -> Option<TypeEntity> {
    match of(ast, var) {
        ReflectedEntity::Type(t) => ast.type_entity(t),
        other => panic!("{var}: {other:?}"),
    }
}

impl Unit<'_> {
    /// The row of `role` at `word` in the only occurrence of `marker`.
    fn row(&self, marker: &str, word: &str, role: RefRole) -> &WrittenRef {
        assert_eq!(self.source.matches(marker).count(), 1, "{marker}");
        let at = self.source.find(marker).unwrap() + marker.find(word).unwrap();
        let lo = self.sm.loc(self.main, u32::try_from(at).unwrap());
        let mut rows =
            self.ast.written_refs.iter().filter(|(_, r)| r.range.lo == lo && r.role == role);
        let (_, row) = rows.next().unwrap_or_else(|| panic!("no {role:?} row: {marker} / {word}"));
        assert!(rows.next().is_none());
        row
    }

    fn row_entity(&self, marker: &str, word: &str, role: RefRole) -> DeclId {
        self.row(marker, word, role).entity.expect("a resolved name")
    }
}

/// `answer` as text that does not depend on the parse: names, positions,
/// contents.
fn describe(ast: &Ast, answer: ReflectedEntity) -> String {
    let ty = |t| print(ast, t);
    match answer {
        ReflectedEntity::Entity { entity, template } => {
            let t = template.map(|t| format!(" of {}", name(ast, t))).unwrap_or_default();
            format!("{:?} {}{t}", ast.decls.get(entity).kind(), name(ast, entity))
        }
        ReflectedEntity::Type(t) => {
            let e = ast.type_entity(t).map(|e| {
                let k = ast.decls.get(e.entity).kind();
                let t = e.template.map(|t| format!(" of {}", name(ast, t))).unwrap_or_default();
                format!(" = {k:?} {}{t}", name(ast, e.entity))
            });
            format!("type {}{}", ty(t), e.unwrap_or_default())
        }
        ReflectedEntity::Part { owner, part } => format!("{part:?} of {}", name(ast, owner)),
        ReflectedEntity::Value(c) => format!("value {}", ty(ast.consts.ty(c))),
        ReflectedEntity::Object(c) => format!("object {}", ty(ast.consts.ty(c))),
        ReflectedEntity::MemberSpec(m) => match ast.reflections.dms(m) {
            None => "no description".to_owned(),
            Some(d) => format!(
                "member {} {:?} align {:?} width {:?} nua {} annotations {:?}",
                ty(d.ty),
                d.name.map(|n| ast.symbols().as_str(n).to_owned()),
                d.alignment,
                d.bit_width,
                d.nua,
                d.annotations
                    .iter()
                    .map(|&a| describe(ast, ast.reflected_entity(a)))
                    .collect::<Vec<_>>()
            ),
        },
        ReflectedEntity::Null => "null".to_owned(),
    }
}

#[test]
fn types_match_their_rows() {
    let src = "namespace n { struct S { }; enum E { e }; using IT = int; }
template<class T> struct CT { struct N { }; enum E { k }; using Al = T; template<class U> struct I { }; };
template<> struct CT<char> { };
template<class T> struct CT<T *> { };
template<class T> using AT = T *;
using A = CT<int>; using CS = const n::S;
Gen<^^n::S> s; Gen<^^n::E> e; Gen<^^n::IT> it; Gen<^^A> al; Gen<^^CS> cs; Gen<^^const n::S> c;
Gen<^^CT<int>> ct; Gen<^^CT<char>> cx; Gen<^^CT<int *>> cp; Gen<^^AT<int>> at;
Gen<^^CT<int>::N> mn; Gen<^^CT<int>::E> me; Gen<^^CT<int>::Al> ma; Gen<^^CT<int>::I<int>> mi;
Gen<^^const A> ca;
Gen<^^int> x1; Gen<^^n::S *> x2; Gen<^^n::S &> x3; Gen<^^n::S[2]> x4; Gen<^^n::S(int)> x5;
";
    parse("types", src, |u| {
        for (var, marker, word, role) in [
            ("s", "^^n::S> s", "S>", RefRole::Type),
            ("e", "^^n::E> e", "E>", RefRole::Type),
            ("it", "^^n::IT> it", "IT", RefRole::Type),
            ("al", "^^A> al", "A", RefRole::Type),
            ("cs", "^^CS> cs", "CS", RefRole::Type),
            ("c", "^^const n::S> c", "S>", RefRole::Type),
            ("ct", "^^CT<int>> ct", "CT", RefRole::Template),
            ("cx", "^^CT<char>> cx", "CT", RefRole::Template),
            ("cp", "^^CT<int *>> cp", "CT", RefRole::Template),
            ("at", "^^AT<int>> at", "AT", RefRole::Template),
            ("mn", "^^CT<int>::N> mn", "N>", RefRole::Type),
            ("me", "^^CT<int>::E> me", "E>", RefRole::Type),
            ("ma", "^^CT<int>::Al> ma", "Al>", RefRole::Type),
            ("mi", "^^CT<int>::I<int>> mi", "I<", RefRole::Template),
        ] {
            let t = type_of(u.ast, var).unwrap_or_else(|| panic!("{var} names nothing"));
            let row = u.row_entity(marker, word, role);
            assert_eq!(t.named(), u.ast.reflected_key(row), "{var}");
            assert_eq!(t.template.is_some(), role == RefRole::Template, "{var}");
        }
        for x in ["x1", "x2", "x3", "x4", "x5"] {
            assert_eq!(type_of(u.ast, x), None, "{x}");
        }
        // The specialization, not only its template.
        for (var, want) in [("ct", "CT<int>"), ("cx", "CT<char>"), ("cp", "CT<int *>")] {
            let t = type_of(u.ast, var).unwrap();
            assert_eq!(name(u.ast, t.entity), want);
            assert_ne!(Some(t.entity), t.template);
        }
        // The known limit: an alias under a qualifier of its own is not
        // kept. The row names the alias `A`, the answer the class.
        let ca = type_of(u.ast, "ca").unwrap();
        assert_eq!(ca, type_of(u.ast, "ct").unwrap());
        let row = u.row_entity("^^const A> ca", "A>", RefRole::Type);
        assert_eq!(name(u.ast, row), "A");
        assert_ne!(ca.named(), u.ast.reflected_key(row));
    });
}

/// A type with written sugar (not a reflection's) names what it names
/// under it.
#[test]
fn type_entity_looks_through_written_sugar() {
    let src = "namespace n { struct S { }; using A = S; template<class T> using AT = T; }
using n::S; using n::A;
n::S v1; S v2; struct S v3; const S v4{}; n::A v5; A v6; const A v7{}; n::AT<S> v8; S (v9);
n::A (*p1); __attribute__((address_space(1))) n::A *p2; template<class T> struct W { T sub; }; W<S> w;
";
    parse("sugar", src, |u| {
        let of = |var: &str| {
            let names = |&d: &DeclId| name(u.ast, d) == var;
            let d = u.ast.decls.ids().find(names).unwrap_or_else(|| panic!("{var}"));
            let mut t = u.ast.decls.get(d).ty().unwrap();
            if let TypeView::Pointer(p) = u.ast.types.view(t.ty()) {
                assert_eq!(u.ast.type_entity(t), None, "{var}");
                t = p;
            }
            name(u.ast, u.ast.type_entity(t).unwrap().named())
        };
        for v in ["v1", "v2", "v3", "v4", "v9", "W<S>::sub"] {
            assert_eq!(of(v), "n::S", "{v}");
        }
        for v in ["v5", "v6", "v7", "p1", "p2"] {
            assert_eq!(of(v), "n::A", "{v}");
        }
        assert_eq!(of("v8"), "n::AT");
    });
}

const DECLARATIONS: &str = "namespace n { void f(int); int v; enum E { en }; struct S { int m; static int s; void g(); };
  template<class T> void ft(T) { } template<class T> int vt = 0; template<class T> struct CT { int m; static int s; void g(); template<class U> void mt(U) { } }; }
template<> void n::ft<char>(char) { }
template<class T> int n::vt<T *> = 1;
namespace al = n;
Gen<^^n::f> f; Gen<^^n::v> v; Gen<^^n::en> en; Gen<^^n::S::m> m; Gen<^^n::S::s> s; Gen<^^n::S::g> g;
Gen<^^n::ft<int>> fi; Gen<^^n::ft<char>> fc; Gen<^^n::vt<int>> vi; Gen<^^n::vt<int *>> vp;
Gen<^^n::CT<int>::m> cm; Gen<^^n::CT<int>::s> cs; Gen<^^n::CT<int>::g> cg; Gen<^^n::CT<int>::mt<int>> cmt;
Gen<^^n> ns; Gen<^^al> na; Gen<^^::> tu;
void control() {
  n::f(1); (void)n::v; (void)n::en; (void)&n::S::m; (void)&n::S::s; (void)&n::S::g;
  n::ft<int>(1); n::ft<char>('c'); (void)n::vt<int>; (void)n::vt<int *>;
  (void)&n::CT<int>::m; (void)&n::CT<int>::s; (void)&n::CT<int>::g; n::CT<int>().mt<int>(1);
  (void)al::v;
}
";

/// Each declaration kind against the row of the same name written without
/// `^^`: `entity` is the row's entity, `template` its `found`.
#[test]
fn declarations_match_their_control_rows() {
    parse("decls", DECLARATIONS, |u| {
        for (var, marker, word) in [
            ("f", "n::f(1)", "f"),
            ("v", "(void)n::v;", "v;"),
            ("en", "(void)n::en", "en"),
            ("m", "&n::S::m", "m"),
            ("s", "&n::S::s", "s"),
            ("g", "&n::S::g", "g"),
            ("cm", "&n::CT<int>::m", "m"),
            ("cs", "&n::CT<int>::s", "s"),
            ("cg", "&n::CT<int>::g", "g"),
        ] {
            let row = u.row(marker, word, RefRole::Expr);
            let want = u.ast.reflected_key(row.entity.unwrap());
            assert_eq!(entity(u.ast, var), (want, None), "{var}");
        }
        for (var, marker, word, role) in [
            ("fi", "n::ft<int>(1)", "ft", RefRole::Expr),
            ("fc", "n::ft<char>('c')", "ft", RefRole::Expr),
            ("vi", "(void)n::vt<int>;", "vt", RefRole::Expr),
            ("vp", "(void)n::vt<int *>;", "vt", RefRole::Expr),
            ("cmt", "n::CT<int>().mt<int>(1)", "mt", RefRole::Member),
        ] {
            let row = u.row(marker, word, role);
            let key = |d: Option<DeclId>| u.ast.reflected_key(d.unwrap());
            assert_eq!(entity(u.ast, var), (key(row.entity), Some(key(row.found))), "{var}");
        }
        let nns = |marker| u.ast.reflected_key(u.row_entity(marker, marker, RefRole::Nns));
        assert_eq!(entity(u.ast, "ns"), (nns("n::f(1)"), None));
        assert_eq!(entity(u.ast, "na"), (nns("al::v"), None), "the alias, not its namespace");
        assert_ne!(entity(u.ast, "na"), entity(u.ast, "ns"));
        assert_eq!(entity(u.ast, "tu"), (u.ast.tu, None));
    });
}

/// The row marked as the operand of the one `^^` in the declaration of
/// `var`, whichever file or module unit it is in.
fn operand<'a>(ast: &'a Ast, var: &str) -> &'a WrittenRef {
    let refs = &ast.written_refs;
    let mut rows = refs
        .reflect_operands()
        .iter()
        .map(|&id| refs.get(id))
        .filter(|r| r.enclosing.is_some_and(|d| name(ast, d).rsplit("::").next() == Some(var)));
    let row = rows.next().unwrap_or_else(|| panic!("no operand row in {var}"));
    assert!(rows.next().is_none(), "two operand rows in {var}");
    row
}

/// The answer for the argument of `var` is what the operand's row names,
/// through [`Ast::reflected_key`]: the entity, and the template as the
/// row's `found`. `at` is the variable whose declaration writes the `^^`.
#[track_caller]
fn matches_operand_at(ast: &Ast, var: &str, at: &str) {
    let row = operand(ast, at);
    let entity = ast.reflected_key(row.entity.unwrap_or_else(|| panic!("{at}: no entity")));
    match of(ast, var) {
        ReflectedEntity::Entity { entity: e, template } => {
            assert_eq!((e, template), (entity, row.found.map(|f| ast.reflected_key(f))), "{var}");
        }
        ReflectedEntity::Type(t) => {
            assert_eq!(ast.type_entity(t).map(TypeEntity::named), Some(entity), "{var}");
        }
        other => panic!("{var}: {other:?}"),
    }
}

#[track_caller]
fn matches_operand(u: &Unit<'_>, var: &str, marker: &str, word: &str, role: RefRole) {
    assert_eq!(operand(u.ast, var).range, u.row(marker, word, role).range, "{var}");
    matches_operand_at(u.ast, var, var);
}

/// Each declaration kind against the row of the operand itself.
#[test]
fn operands_match_their_rows() {
    let src = format!(
        "{DECLARATIONS}struct P {{ int a, b; }}; constexpr P pair{{1, 2}}; auto [b0, b1] = pair;\n\
         Gen<^^b0> bi;\n"
    );
    parse("operands", &src, |u| {
        for (var, marker, word) in [
            ("f", "^^n::f> f", "f"),
            ("v", "^^n::v> v", "v>"),
            ("en", "^^n::en> en", "en"),
            ("m", "^^n::S::m> m", "m>"),
            ("s", "^^n::S::s> s", "s>"),
            ("g", "^^n::S::g> g", "g>"),
            ("cm", "^^n::CT<int>::m> cm", "m>"),
            ("cs", "^^n::CT<int>::s> cs", "s>"),
            ("cg", "^^n::CT<int>::g> cg", "g>"),
            ("bi", "^^b0> bi", "b0"),
        ] {
            matches_operand(u, var, marker, word, RefRole::Expr);
            assert_eq!(entity(u.ast, var).1, None, "{var}");
        }
        let binding = u.ast.decls.get(entity(u.ast, "bi").0).kind();
        assert_eq!(binding, DeclKind::Binding);
    });
}

/// Templates, concepts and specializations: a template by itself has no
/// `found`, a specialization has the template there.
#[test]
fn template_operands_match_their_rows() {
    let src = format!(
        "{DECLARATIONS}namespace n {{ template<class T> using AT = CT<T>; template<class T> concept C = true; }}\n\
         Gen<^^n::ft> tf; Gen<^^n::vt> tv; Gen<^^n::CT> tc; Gen<^^n::AT> ta; Gen<^^n::C> co;\n\
         template<template<class> class TT> struct H {{ static constexpr Gen<^^TT> tt{{}}; }}; H<n::CT> h; auto *use = &H<n::CT>::tt;\n"
    );
    parse("template-operands", &src, |u| {
        for (var, marker, word, role) in [
            ("tf", "^^n::ft> tf", "ft", RefRole::Expr),
            ("tv", "^^n::vt> tv", "vt", RefRole::Expr),
            ("tc", "^^n::CT> tc", "CT", RefRole::Template),
            ("ta", "^^n::AT> ta", "AT", RefRole::Template),
            ("co", "^^n::C> co", "C", RefRole::Concept),
        ] {
            matches_operand(u, var, marker, word, role);
            assert_eq!(entity(u.ast, var).1, None, "{var}");
        }
        for (var, marker, word) in [
            ("fi", "^^n::ft<int>> fi", "ft"),
            ("fc", "^^n::ft<char>> fc", "ft"),
            ("vi", "^^n::vt<int>> vi", "vt"),
            ("vp", "^^n::vt<int *>> vp", "vt"),
            ("cmt", "^^n::CT<int>::mt<int>> cmt", "mt"),
        ] {
            matches_operand(u, var, marker, word, RefRole::Expr);
            assert!(entity(u.ast, var).1.is_some(), "{var}");
        }
        // `^^TT` names the parameter; what it reflects in a specialization
        // is what the argument there names.
        let parameter = u.row("^^TT>", "TT", RefRole::Template).entity.unwrap();
        assert_eq!(u.ast.decls.get(parameter).kind(), DeclKind::TemplateTemplateParm);
        let argument = u.row_entity("H<n::CT> h", "CT", RefRole::Template);
        assert_eq!(entity(u.ast, "tt"), (u.ast.reflected_key(argument), None));
    });
}

/// An alias of a namespace is the alias, in the row as in the answer; the
/// global namespace has no name and no row.
#[test]
fn namespace_operands_match_their_rows() {
    parse("namespace-operands", DECLARATIONS, |u| {
        matches_operand(u, "ns", "^^n> ns", "n", RefRole::Nns);
        matches_operand(u, "na", "^^al> na", "al", RefRole::Nns);
        let kind = |var| u.ast.decls.get(operand(u.ast, var).entity.unwrap()).kind();
        assert_eq!((kind("ns"), kind("na")), (DeclKind::Namespace, DeclKind::NamespaceAlias));
        assert_eq!(entity(u.ast, "tu"), (u.ast.tu, None));
        let at = u32::try_from(u.source.find("^^::> tu").unwrap()).unwrap();
        let (lo, hi) = (u.sm.loc(u.main, at), u.sm.loc(u.main, at + 4));
        let inside = |r: &WrittenRef| lo <= r.range.lo && r.range.lo < hi;
        assert!(!u.ast.written_refs.iter().any(|(_, r)| inside(r)));
    });
}

/// A member of an anonymous union is its `IndirectField` in the row, as in
/// the row of `&O::ua`; a namespace-scope one is the `Field`.
#[test]
fn anonymous_union_operand_matches_through_its_leaf() {
    let src = "struct O { union { int ua; int ub; }; }; static union { int ga; };
Gen<^^O::ua> m; Gen<^^ga> g;
void control() { (void)&O::ua; }
";
    parse("union-operands", src, |u| {
        matches_operand(u, "m", "^^O::ua> m", "ua", RefRole::Expr);
        matches_operand(u, "g", "^^ga> g", "ga", RefRole::Expr);
        let (m, row) = (entity(u.ast, "m").0, operand(u.ast, "m").entity.unwrap());
        assert_eq!(u.ast.decls.get(row).kind(), DeclKind::IndirectField);
        assert_ne!(row, m);
        assert_eq!(u.ast.reflected_key(row), m);
        assert_eq!(row, u.row_entity("&O::ua", "ua", RefRole::Expr));
        let g = operand(u.ast, "g").entity.unwrap();
        assert_eq!(u.ast.decls.get(g).kind(), DeclKind::Field);
        assert_eq!(g, entity(u.ast, "g").0);
    });
}

/// The raw id of a row is not the entity's: a friend of a class template
/// declared the function first and the call names its latest declaration
/// (three ids), and an anonymous union's member is named through its
/// `IndirectField` (two). `reflected_key` answers both; each step of it
/// alone fails one of them.
#[test]
fn rows_compare_through_reflected_key_only() {
    let src = "template<class T> struct X { friend void ff(int); };
void ff(int); void ff(int);
struct O { union { int ua; int ub; }; };
Gen<^^ff> f; Gen<^^O::ua> m;
void control() { ff(1); (void)&O::ua; }
";
    parse("raw", src, |u| {
        let ast = u.ast;
        let (f, m) = (entity(ast, "f").0, entity(ast, "m").0);
        let row_f = u.row_entity("ff(1)", "ff", RefRole::Expr);
        let row_m = u.row_entity("&O::ua", "ua", RefRole::Expr);
        assert!(row_f != f && row_f != ast.first(row_f) && ast.first(row_f) != f, "three ids");
        assert_ne!(row_m, m, "two ids");
        assert_eq!(ast.decls.get(row_m).kind(), DeclKind::IndirectField);
        assert_eq!(ast.decls.get(m).kind(), DeclKind::Field);
        assert_eq!((ast.reflected_key(row_f), ast.reflected_key(row_m)), (f, m));
        assert_eq!(ast.entity_key(row_f), f);
        assert_ne!(ast.entity_key(row_m), m, "the entity key alone is not enough");
        assert_eq!(ast.indirect_field_leaf(row_f), None, "nor is the leaf alone");
    });
}

/// `template` is compared with a row's `found`, which is the using-shadow
/// when a using-declaration brought the template in.
#[test]
fn a_shadow_in_found_is_looked_through() {
    let src = "namespace n { template<class T> void ft(T) { } }
Gen<^^n::ft<int>> f;
void control() { using n::ft; ft<int>(1); }
";
    parse("shadow", src, |u| {
        let row = u.row("; ft<int>(1)", "ft", RefRole::Expr);
        let found = row.found.unwrap();
        assert_eq!(u.ast.decls.get(found).kind(), DeclKind::UsingShadow);
        let want = (u.ast.reflected_key(row.entity.unwrap()), Some(u.ast.reflected_key(found)));
        assert_eq!(entity(u.ast, "f"), want);
    });
}

fn part(ast: &Ast, var: &str) -> (DeclId, ReflectedPart) {
    match of(ast, var) {
        ReflectedEntity::Part { owner, part } => (owner, part),
        other => panic!("{var}: {other:?}"),
    }
}

#[test]
fn parameters() {
    let src = "template<class... Ts> void pk(int a, Ts... ts, int z) { (void)z; }
namespace n { void one(int a, int b); void one(int c, int d) { (void)d; } }
namespace o { void one(long k) { (void)k; } }
consteval info nth(info ns, int i) { return members_of(ns, uc)[i]; }
namespace both { void h(int a, int b); void h(long k) { (void)k; } }
Gen<parameters_of(^^n::one)[0]> n0; Gen<parameters_of(^^n::one)[1]> n1; Gen<parameters_of(^^o::one)[0]> o0;
Gen<parameters_of(nth(^^both, 0))[0]> h0; Gen<parameters_of(nth(^^both, 1))[0]> h1;
Gen<parameters_of(^^pk<char, long>)[3]> pz; Gen<parameters_of(^^pk<char, long>)[1]> p1;
void w(int a);
void w(int b) { constexpr info r = variable_of(parameters_of(^^w)[0]); Gen<r> var; Gen<parameters_of(^^w)[0]> par; (void)b; }
";
    parse("params", src, |u| {
        let ast = u.ast;
        let (n, p1) = part(ast, "n1");
        assert_eq!(p1, ReflectedPart::Param(1));
        assert_eq!(part(ast, "n0"), (n, ReflectedPart::Param(0)));
        // From a row to the part: the row names the definition's `ParmVar`.
        let to_part = |marker: &str, word: &str| {
            let p = u.row_entity(marker, word, RefRole::Expr);
            let i = ast.decls.param(p).unwrap().index;
            let f = ast.decls.get(p).ctx().unwrap();
            (ast.reflected_key(f), ReflectedPart::Param(u32::from(i)), f)
        };
        let (f, i, def) = to_part("(void)d; } }", "d;");
        assert_eq!((f, i), (n, ReflectedPart::Param(1)));
        assert_ne!(def, n, "the definition is a later declaration");
        // Two overloads' parameters.
        let (h0, h1) = (part(ast, "h0"), part(ast, "h1"));
        assert_eq!((h0.1, h1.1), (ReflectedPart::Param(0), ReflectedPart::Param(0)));
        assert_ne!(h0.0, h1.0);
        assert_ne!(part(ast, "o0").0, n);
        // The elements of a pack are counted.
        assert_eq!(part(ast, "p1").1, ReflectedPart::Param(1));
        assert_eq!(part(ast, "pz").1, ReflectedPart::Param(3));
        assert_eq!(name(ast, part(ast, "pz").0), "pk<char, long>");
        // `variable_of` is the definition's variable, an entity.
        let b = u.row_entity("par; (void)b;", "b", RefRole::Expr);
        assert_eq!(entity(ast, "var"), (b, None));
        assert_eq!(part(ast, "par").1, ReflectedPart::Param(0));
    });
}

/// The owner of a part is keyed as an entity is: here a friend of a class
/// template declared the function first.
#[test]
fn the_owner_of_a_part_is_an_entity_key() {
    let src = "template<class T> struct X { friend void ff(int); };
void ff([[=1]] int);
Gen<^^ff> f; Gen<parameters_of(^^ff)[0]> p; Gen<annotations_of(parameters_of(^^ff)[0])[0]> a;
void control() { ff(1); }
";
    parse("owner", src, |u| {
        let f = entity(u.ast, "f").0;
        let row = u.row_entity("ff(1)", "ff", RefRole::Expr);
        assert_ne!(f, u.ast.first(row), "the key is not the first declaration of the chain");
        assert_eq!(part(u.ast, "p"), (f, ReflectedPart::Param(0)));
        let on = AnnotatedPlace::Param(0);
        assert_eq!(part(u.ast, "a"), (f, ReflectedPart::Annotation { on, ordinal: Some(0) }));
    });
}

#[test]
fn bases() {
    let src = "struct A { }; struct B { }; struct D; struct D : A, virtual B { };
template<class... Ts> struct P : Ts... { }; struct Q : D { };
Gen<bases_of(^^D, uc)[0]> d0; Gen<bases_of(^^D, uc)[1]> d1; Gen<bases_of(^^P<A, B>, uc)[1]> p1;
Gen<bases_of(^^Q, uc)[0]> q0; Gen<^^D> d; Gen<^^P<A, B>> p;
";
    parse("bases", src, |u| {
        let class = |var| type_of(u.ast, var).unwrap().entity;
        assert_eq!(part(u.ast, "d0"), (class("d"), ReflectedPart::Base(0)));
        assert_eq!(part(u.ast, "d1"), (class("d"), ReflectedPart::Base(1)));
        assert_eq!(part(u.ast, "p1"), (class("p"), ReflectedPart::Base(1)));
        assert_eq!(part(u.ast, "q0").1, ReflectedPart::Base(0));
        assert_ne!(part(u.ast, "q0"), part(u.ast, "d0"));
    });
}

#[test]
fn annotations_say_where_they_are() {
    let src = "struct [[=1]] F; struct [[=2]] [[=3]] F { };
struct B { }; struct B2 { }; struct [[=4]] D : [[=5]] B, [[=6]] [[=7]] B2 { };
void fp([[=8]] int p, int); void fp([[=9]] int q, [[=10]] int r) { }
[[=11]] void fn(); [[=12]] void fn();
[[=13]] inline int sa = 0, sb = 0;
template<class T> struct [[=14]] CT : [[=15]] T { };
template<class... Ts> void pk([[=16]] Ts... ts) { }
consteval info ann(info r, int i) { return annotations_of(r)[i]; }
consteval info base(int i) { return bases_of(^^D, uc)[i]; }
consteval info par(info f, int i) { return parameters_of(f)[i]; }
Gen<ann(^^F, 0)> f0; Gen<ann(^^F, 1)> f1; Gen<ann(^^F, 2)> f2;
Gen<ann(^^D, 0)> d0; Gen<ann(base(0), 0)> b0; Gen<ann(base(1), 0)> b10; Gen<ann(base(1), 1)> b11;
Gen<ann(par(^^fp, 0), 0)> p0; Gen<ann(par(^^fp, 0), 1)> p1; Gen<ann(par(^^fp, 1), 0)> q0;
Gen<ann(^^fn, 0)> n0; Gen<ann(^^fn, 1)> n1;
Gen<ann(^^sa, 0)> a0; Gen<ann(^^sb, 0)> a1;
Gen<ann(^^CT<B>, 0)> c0; Gen<ann(bases_of(^^CT<B>, uc)[0], 0)> cb;
Gen<ann(par(^^pk<int, long>, 0), 0)> k0; Gen<ann(par(^^pk<int, long>, 1), 0)> k1;
";
    parse("annots", src, |u| {
        use AnnotatedPlace::{Base, Entity, Param};
        for (var, owner, place, ordinal) in [
            ("f0", "F", Entity, 0),
            ("f1", "F", Entity, 1),
            ("f2", "F", Entity, 2),
            ("d0", "D", Entity, 0),
            ("b0", "D", Base(0), 0),
            ("b10", "D", Base(1), 0),
            ("b11", "D", Base(1), 1),
            ("p0", "fp", Param(0), 0),
            ("p1", "fp", Param(0), 1),
            ("q0", "fp", Param(1), 0),
            ("n0", "fn", Entity, 0),
            ("n1", "fn", Entity, 1),
            ("a0", "sa", Entity, 0),
            ("c0", "CT<B>", Entity, 0),
            ("cb", "CT<B>", Base(0), 0),
            ("k0", "pk<int, long>", Param(0), 0),
            ("k1", "pk<int, long>", Param(1), 0),
        ] {
            let (o, p) = part(u.ast, var);
            assert_eq!(name(u.ast, o), owner, "{var}");
            assert_eq!(o, u.ast.entity_key(o), "{var}");
            let ordinal = Some(ordinal);
            assert_eq!(p, ReflectedPart::Annotation { on: place, ordinal }, "{var}");
        }
        assert_ne!(of(u.ast, "d0"), of(u.ast, "b0"), "ordinal 0 of the class and of its base");
        // One attribute of two declarators is one annotation, the first's.
        assert_eq!(arg(u.ast, "a0"), arg(u.ast, "a1"));
    });
}

/// An explicit specialization drops the annotations instantiated from the
/// pattern; a reflection of one taken before has no position any more.
#[test]
fn a_dropped_annotation_has_no_ordinal() {
    let src = "template<class T> [[=1]] void ft(T);
constexpr info early = annotations_of(^^ft<char>)[0];
template<> [[=2]] void ft<char>(char);
Gen<early> gone; Gen<annotations_of(^^ft<char>)[0]> own; Gen<annotations_of(^^ft<int>)[0]> other;
";
    parse("dropped", src, |u| {
        let place = |ordinal| ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal };
        let gone = part(u.ast, "gone");
        assert_eq!((name(u.ast, gone.0).as_str(), gone.1), ("ft<char>", place(None)));
        assert_eq!(part(u.ast, "own"), (gone.0, place(Some(0))));
        assert_eq!(part(u.ast, "other").1, place(Some(0)));
        assert_ne!(part(u.ast, "other").0, gone.0);
    });
}

#[test]
fn values_objects_and_the_variable_are_three() {
    let src = "inline int v = 0; inline int arr[2] = {};
Gen<reflect_object(v)> o; Gen<reflect_constant(&v)> p; Gen<^^v> d; Gen<reflect_constant(7)> seven;
struct L { int a; }; Gen<reflect_constant(L{3})> l; Gen<reflect_object(arr[1])> el; Gen<info{}> null;
";
    parse("values", src, |u| {
        let ast = u.ast;
        let [object, value, var] = ["o", "p", "d"].map(|x| of(ast, x));
        assert!(object != value && object != var && value != var, "{object:?} {value:?} {var:?}");
        let var = entity(ast, "d").0;
        let ReflectedEntity::Object(c) = object else { panic!("{object:?}") };
        let Some(Scalar::Pointer { base, offset: 0, .. }) = ast.consts.scalar(c) else {
            panic!("a pointer")
        };
        assert_eq!(base, PtrBase::Decl(var));
        assert!(matches!(value, ReflectedEntity::Value(_)), "{value:?}");
        let ReflectedEntity::Value(seven) = of(ast, "seven") else { panic!("a value") };
        assert!(matches!(ast.consts.scalar(seven), Some(Scalar::Int { .. })));
        // A class value is its template parameter object, whose content is
        // readable; an array element is a subobject.
        let ReflectedEntity::Object(l) = of(ast, "l") else { panic!("an object") };
        let Some(Scalar::Pointer { base: PtrBase::Decl(l), .. }) = ast.consts.scalar(l) else {
            panic!("a pointer to a declaration")
        };
        assert!(ast.templates.param_object_value(l).is_some());
        assert!(matches!(of(ast, "el"), ReflectedEntity::Object(_)));
        assert_eq!(of(ast, "null"), ReflectedEntity::Null);
        // An id the table did not hand out.
        let past = ReflectionId::from_raw(u32::MAX).unwrap();
        assert_eq!(ast.reflected_entity(past), ReflectedEntity::Null);
    });
}

/// Entities nobody wrote have an answer, equal to that of the direct `^^`
/// where there is one.
#[test]
fn unwritten_entities() {
    let src = "namespace n { struct S { int m; }; using A = S; template<class T> struct CT { }; template<class T> int vt = 0; }
extern n::A av;
consteval info sub(info t) { info a[1] = {^^int}; return substitute(t, a); }
Gen<sub(^^n::CT)> sc; Gen<^^n::CT<int>> dc; Gen<sub(^^n::vt)> sv; Gen<^^n::vt<int>> dv;
Gen<type_of(^^av)> ty; Gen<dealias(^^n::A)> da; Gen<^^n::S> s; Gen<^^n::A> a;
Gen<members_of(^^n::S, uc)[0]> m0; Gen<^^n::S::m> m; Gen<members_of(^^n::S, uc)[1]> ctor;
struct { int um; } un; Gen<^^decltype(un)> u; enum { ue }; Gen<^^decltype(ue)> ute;
";
    parse("unwritten", src, |u| {
        let ast = u.ast;
        for (a, b) in [("sc", "dc"), ("sv", "dv"), ("da", "s"), ("m0", "m")] {
            assert_eq!(of(ast, a), of(ast, b), "{a}");
        }
        assert_eq!(type_of(ast, "ty"), type_of(ast, "s"));
        assert_ne!(type_of(ast, "a"), type_of(ast, "s"), "an alias is not its target");
        assert_eq!(name(ast, type_of(ast, "a").unwrap().entity), "n::A");
        let ctor = entity(ast, "ctor").0;
        assert_eq!(ast.decls.get(ctor).kind(), DeclKind::CXXConstructor);
        assert_eq!(ast.written_refs.iter().filter(|(_, r)| r.entity == Some(ctor)).count(), 0);
        for (var, kind) in [("u", DeclKind::CXXRecord), ("ute", DeclKind::Enum)] {
            let t = type_of(ast, var).unwrap();
            assert_eq!((ast.decls.get(t.entity).kind(), t.template), (kind, None), "{var}");
        }
    });
}

#[test]
fn look_alikes_are_distinct() {
    let src = "template<class T> void ft(T); template<class T> int vt = 0; template<class T> struct CT { };
template<class T> using AT = CT<T>; struct S { }; using A = S; template<class T> concept C = true;
Gen<^^ft> f; Gen<^^ft<int>> fi; Gen<^^vt> v; Gen<^^vt<int>> vi; Gen<^^CT> c; Gen<^^CT<int>> ci;
Gen<^^AT> t; Gen<^^AT<int>> ti; Gen<^^S> s; Gen<^^A> a; Gen<^^C> cc;
";
    parse("alikes", src, |u| {
        let ast = u.ast;
        for (whole, spec) in [("f", "fi"), ("v", "vi")] {
            let (t, none) = entity(ast, whole);
            let (e, template) = entity(ast, spec);
            assert_eq!((none, template), (None, Some(t)), "{spec}");
            assert_ne!(e, t);
        }
        for (whole, spec) in [("c", "ci"), ("t", "ti")] {
            let t = entity(ast, whole).0;
            assert_eq!(type_of(ast, spec).unwrap().template, Some(t), "{spec}");
            assert_ne!(of(ast, whole), of(ast, spec));
        }
        assert_ne!(type_of(ast, "s"), type_of(ast, "a"));
        assert_ne!(type_of(ast, "ci"), type_of(ast, "ti"));
        assert_eq!(ast.decls.get(entity(ast, "cc").0).kind(), DeclKind::Concept);
    });
}

#[test]
fn info_variables_at_every_scope() {
    let src = "struct S { }; void f();
constexpr info ns = ^^S; struct K { static constexpr info cl = ^^f; };
Gen<ns> g1; Gen<K::cl> g2; Gen<^^S> s; Gen<^^f> f0;
void body() { constexpr info bl = ^^S; static constexpr info sl = ^^f; Gen<bl> g3; Gen<sl> g4; }
";
    parse("vars", src, |u| {
        for (var, direct) in [("g1", "s"), ("g3", "s"), ("g2", "f0"), ("g4", "f0")] {
            assert_eq!(arg(u.ast, var), arg(u.ast, direct));
            assert_eq!(of(u.ast, var), of(u.ast, direct));
        }
        assert_ne!(of(u.ast, "s"), of(u.ast, "f0"));
    });
}

/// Every kind once, declared so that a module interface can export it.
const EVERY_KIND: &str = "namespace n { struct [[=1]] S { int m; void g(); }; enum E { en }; using A = S; void f(int a, [[=2]] int b); extern int v;
  template<class T> struct CT { }; template<class T> void ft(T); template<class T> int vt = 0; template<class T> using AT = CT<T>; template<class T> concept C = true;
  struct D : [[=3]] S { }; struct O { union { int ua; int ub; }; }; }
namespace al = n;
template<info R> struct Gen { };
constexpr inline auto uc = access_context::unchecked();
extern Gen<^^n::S> k01; extern Gen<^^n::A> k02; extern Gen<^^const n::S> k03; extern Gen<^^n::S *> k04; extern Gen<^^n::E> k05;
extern Gen<^^n::CT<int>> k06; extern Gen<^^n::AT<int>> k07; extern Gen<^^n::f> k08; extern Gen<^^n::v> k09; extern Gen<^^n::en> k10;
extern Gen<^^n::S::m> k11; extern Gen<^^n::S::g> k12; extern Gen<^^n::ft<int>> k13; constexpr inline info vti = ^^n::vt<int>; extern Gen<vti> k14; extern Gen<^^n::CT> k15;
extern Gen<^^n::ft> k16; extern Gen<^^n::vt> k17; extern Gen<^^n::AT> k18; extern Gen<^^n::C> k19; extern Gen<^^n> k20; extern Gen<^^al> k21;
extern Gen<^^n::O::ua> k22; extern Gen<bases_of(^^n::D, uc)[0]> k23; extern Gen<parameters_of(^^n::f)[1]> k24;
extern Gen<annotations_of(^^n::S)[0]> k25; extern Gen<annotations_of(bases_of(^^n::D, uc)[0])[0]> k26; extern Gen<annotations_of(parameters_of(^^n::f)[1])[0]> k27;
extern Gen<reflect_constant(7)> k28; extern Gen<reflect_object(n::v)> k29; extern Gen<info{}> k30;
extern Gen<data_member_spec(^^n::A, {.name = \"a\", .alignment = 16})> k31;
extern Gen<data_member_spec(^^int, {.bit_width = 3})> k32;
extern Gen<data_member_spec(^^n::S, {.name = \"b\", .no_unique_address = true})> k33;
";

const EVERY_ANSWER: [&str; 33] = [
    "type S = CXXRecord n::S",
    "type A = TypeAlias n::A",
    "type const S = CXXRecord n::S",
    "type S *",
    "type E = Enum n::E",
    "type CT<int> = CXXRecord n::CT<int> of n::CT",
    "type AT<int> = TypeAliasTemplate n::AT of n::AT",
    "Function n::f",
    "Var n::v",
    "EnumConstant n::en",
    "Field n::S::m",
    "CXXMethod n::S::g",
    "Function n::ft<int> of n::ft",
    "Var n::vt<int> of n::vt",
    "ClassTemplate n::CT",
    "FunctionTemplate n::ft",
    "VarTemplate n::vt",
    "TypeAliasTemplate n::AT",
    "Concept n::C",
    "Namespace n",
    "NamespaceAlias al",
    "Field n::O::(anonymous union)::ua",
    "Base(0) of n::D",
    "Param(1) of n::f",
    "Annotation { on: Entity, ordinal: Some(0) } of n::S",
    "Annotation { on: Base(0), ordinal: Some(0) } of n::D",
    "Annotation { on: Param(1), ordinal: Some(0) } of n::f",
    "value int",
    "object int *",
    "null",
    "member S Some(\"a\") align Some(16) width None nua false annotations []",
    "member int None align None width Some(3) nua false annotations []",
    "member S Some(\"b\") align None width None nua true annotations []",
];

fn every_answer(ast: &Ast) -> Vec<String> {
    (1..=EVERY_ANSWER.len()).map(|i| describe(ast, of(ast, &format!("k{i:02}")))).collect()
}

/// The variables of [`EVERY_KIND`] whose `^^` operand has one name, against
/// that name's row; `k14`'s is written in `vti`, and `k04` is a pointer.
fn every_operand_matches(ast: &Ast) {
    for i in (1..=22).filter(|&i| i != 4) {
        let var = format!("k{i:02}");
        matches_operand_at(ast, &var, if i == 14 { "vti" } else { &var });
    }
    assert_eq!(type_of(ast, "k04"), None);
}

fn header() -> String {
    format!("#pragma once\n#include \"meta.h\"\nusing namespace std::meta;\n{EVERY_KIND}")
}

/// Runs `kiln++` in `dir`: its standard error.
fn kiln(dir: &Path, flags: &[&str]) -> String {
    let exe = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let out = Command::new(exe)
        .args(FLAGS)
        .args(flags)
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .expect("kiln++");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{flags:?}\n{err}");
    err.into_owned()
}

/// The finished `-fsyntax-only` parse, and one with an error after the
/// declarations: every kind answers, the descriptions of data members
/// included.
#[test]
fn every_kind_after_a_finished_parse_and_one_with_errors() {
    let dir = scratch("every");
    let got = run(&dir, &[], &header(), false, |fe| every_answer(fe.ast));
    assert_eq!(got, EVERY_ANSWER);
    let bad = format!("{}int bad = undeclared;\nstruct T {{ }};\n", header());
    let got = run(&dir, &[], &bad, true, |fe| every_answer(fe.ast));
    assert_eq!(got, EVERY_ANSWER);
}

#[test]
fn every_kind_from_a_restored_pch() {
    let dir = scratch("every-pch");
    std::fs::write(dir.join("meta.h"), META).unwrap();
    std::fs::write(dir.join("k.h"), header()).unwrap();
    kiln(
        &dir,
        &["-fkiln-pch-snapshot", "-fkiln-written-refs", "-x", "c++-header", "k.h", "-o", "k.pch"],
    );
    let pch = std::fs::read(dir.join("k.pch")).unwrap();
    let layout = kiln_driver::pch_fuzz::layout(&pch).expect("pch layout");
    let section = &pch[layout.snapshot().expect("snapshot section")];
    let start = kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut r = kiln_snap::Reader::new(&section[start..]);
    let sm: SourceManager = r.get().expect("SourceManager");
    sm.set_work_dir(WorkDir::at(&dir).unwrap());
    let interner: Arc<Interner> = r.get().expect("Interner");
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut r).expect("DiagEngine");
    let mut pp = Preprocessor::new(&sm, &engine, &interner, PpOptions::new(Std::Cxx26));
    pp.snap_restore(&mut r).expect("Preprocessor");
    let opts = ParseOptions {
        std: Std::Cxx26,
        reflection: true,
        written_refs: true,
        ..ParseOptions::default()
    };
    let target = Target::from_triple(TARGET).unwrap();
    let limits = ConstexprLimits::default();
    let mut sema =
        kiln_parse::new_sema(Arc::clone(&interner), &engine, target.clone(), &opts, limits);
    sema.snap_restore(&mut r).expect("Sema");
    pp.snap_restore_record(&mut r).expect("PpRecord");
    let next = sm.add_virtual("use.cpp", "int after_pch;\n".to_owned()).unwrap();
    pp.enter_next_main_file(next).expect("enter main");
    let (tu, _) = kiln_parse::continue_preprocessed(sema, pp, &target, &opts);
    assert_eq!(engine.error_count(), 0);
    assert_eq!(every_answer(&tu.ast), EVERY_ANSWER);
    every_operand_matches(&tu.ast);
}

/// The importer of a named module. An interface with a reflection has no
/// declaration image, whatever the flags: its importer parses it.
#[test]
fn every_kind_in_an_importer() {
    let dir = scratch("every-importer");
    std::fs::write(dir.join("meta.h"), META).unwrap();
    let unit = format!(
        "module;\n#include \"meta.h\"\nexport module k;\nusing namespace std::meta;\n\
         export {{\n{EVERY_KIND}}}\n"
    );
    std::fs::write(dir.join("k.cppm"), unit).unwrap();
    kiln(&dir, &["-fkiln-written-refs", "--precompile", "k.cppm", "-o", "k.pcm"]);
    // The same operands written in the importer, against the unit's
    // entities.
    let user = "import k;\nauto *use = &k01;\n\
        Gen<^^n::S> u01; Gen<^^n::A> u02; Gen<^^n::E> u05; Gen<^^n::CT<int>> u06; Gen<^^n::AT<int>> u07;\n\
        Gen<^^n::f> u08; Gen<^^n::v> u09; Gen<^^n::en> u10; Gen<^^n::S::m> u11; Gen<^^n::S::g> u12;\n\
        Gen<^^n::ft<int>> u13; Gen<^^n::CT> u15; Gen<^^n::ft> u16; Gen<^^n::vt> u17; Gen<^^n::AT> u18;\n\
        Gen<^^n::C> u19; Gen<^^n> u20; Gen<^^al> u21; Gen<^^n::O::ua> u22;\n";
    let got = run(&dir, &["-fmodule-file=k=k.pcm"], user, false, |fe| {
        every_operand_matches(fe.ast);
        for i in (1..=22).filter(|i| ![3, 4, 14].contains(i)) {
            let (unit, user) = (format!("k{i:02}"), format!("u{i:02}"));
            matches_operand_at(fe.ast, &user, &user);
            assert_eq!(of(fe.ast, &user), of(fe.ast, &unit), "{user}");
        }
        every_answer(fe.ast)
    });
    assert_eq!(got, EVERY_ANSWER);
}

/// A description that is not in the table is refused, not guessed.
#[test]
fn a_member_spec_without_its_description_is_refused() {
    let sm = SourceManager::new();
    let source = format!("{META}{}Gen<data_member_spec(^^int, {{.name = \"a\"}})> d;\n", {
        PRELUDE.strip_prefix("#include \"meta.h\"\n").unwrap()
    });
    let source = source.replace("#pragma once\n", "");
    let file = sm.add_virtual("t.cpp", source).unwrap();
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let target = Target::from_triple(TARGET).unwrap();
    let limits = ConstexprLimits::default();
    let mut tu = kiln_parse::parse_tu(&sm, &interner, file, &engine, target, &opts, limits);
    assert_eq!(engine.error_count(), 0);
    let whole = describe(&tu.ast, of(&tu.ast, "d"));
    assert_eq!(whole, "member int Some(\"a\") align None width None nua false annotations []");
    tu.ast.reflections.set_dms(Vec::new());
    assert_eq!(describe(&tu.ast, of(&tu.ast, "d")), "no description");
}

/// Two reflections are equal exactly when their answers are: over every
/// reflection of the two large sources above.
#[test]
fn distinct_reflections_have_distinct_answers() {
    let dir = scratch("distinct");
    for source in [header(), format!("{PRELUDE}{DECLARATIONS}")] {
        run(&dir, &[], &source, false, |fe| {
            let n = u32::try_from(fe.ast.reflections.len()).unwrap();
            assert!(n >= 17, "{n}");
            let mut seen = std::collections::HashMap::new();
            for raw in 1..=n {
                let answer = fe.ast.reflected_entity(ReflectionId::from_raw(raw).unwrap());
                if let Some(other) = seen.insert(answer, raw) {
                    panic!("reflections {other} and {raw} both answer {answer:?}");
                }
            }
        });
    }
}

/// `legacy` moves into `now` between two parses. The key of the reflected
/// entity follows the move, and does not meet the entity of the same name
/// in another namespace.
#[test]
fn a_move_maps_one_to_one() {
    let pre =
        "namespace legacy { struct T { }; void f(); } namespace other { struct T { }; void f(); }
Gen<^^legacy::T> a; Gen<^^other::T> b; Gen<^^legacy::f> fa; Gen<^^other::f> fb;
void control() { legacy::T t; other::T o; legacy::f(); other::f(); }
";
    let post = pre
        .replace(
            "namespace legacy { struct T { }; void f(); }",
            "namespace now { namespace legacy { struct T { }; void f(); } }",
        )
        .replace("legacy::", "now::legacy::");
    let keys = |test, source: &str, rename: Option<NamespaceRename<'_>>| {
        let q = if source.contains("now::") { "now::legacy::" } else { "legacy::" };
        parse(test, source, |u| {
            let row =
                |marker: String, word, role| u.ast.reflected_key(u.row_entity(&marker, word, role));
            let rows = [
                row(format!("{q}T t;"), "T t", RefRole::Type),
                row("other::T o;".to_owned(), "T o", RefRole::Type),
                row(format!("{q}f();"), "f()", RefRole::Expr),
                row("other::f();".to_owned(), "f()", RefRole::Expr),
            ];
            let answers = [
                type_of(u.ast, "a").unwrap().named(),
                type_of(u.ast, "b").unwrap().named(),
                entity(u.ast, "fa").0,
                entity(u.ast, "fb").0,
            ];
            assert_eq!(answers, rows);
            let operands = ["a", "b", "fa", "fb"].map(|v| operand(u.ast, v).entity.unwrap());
            assert_eq!(answers, operands.map(|d| u.ast.reflected_key(d)));
            answers.map(|d| decl_identity_key(u.ast, u.sm, d, rename).expect("a key"))
        })
    };
    let rename = NamespaceRename { from: &["legacy"], to: &["now", "legacy"] };
    let moved = keys("move-pre", pre, Some(rename));
    let after = keys("move-post", &post, None);
    let before = keys("move-same", pre, None);
    for (i, k) in moved.iter().enumerate() {
        for (j, l) in after.iter().enumerate() {
            assert_eq!(k == l, i == j, "{i} {j}");
        }
        assert_eq!(before[i] == after[i], i % 2 == 1, "only `legacy` moved");
    }
}
