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

use std::collections::HashMap;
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
use kiln_source::{FileId, SourceManager, Span, WorkDir};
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
    // `parent_of` gives one from a non-dependent alias declared in a
    // template (`parent_of(gx<int>(0))`: of the alias `gx` returns).
    let scoped = [
        "access_context::current()",
        "current_function()",
        "current_class()",
        "parent_of(^^",
        "parent_of(gx<",
    ]
    .iter()
    .any(|call| source.contains(call));
    let r = run_front_end("kiln++", &args, opts, |fe| {
        assert_eq!(answers_holding_a_pattern(fe.ast) != 0, scoped);
        check(fe)
    })
    .unwrap();
    assert_eq!(r.errors != 0, errors, "{:?}", r.first_error);
    r.value.expect("the front end ran")
}

/// How many reflections of `ast` have an answer whose `entity` or `owner`
/// [`Ast::reflected_key`] changes: a template's pattern, or as an `owner`
/// also a class template partial specialization. In the sources of this
/// file only what is current in a template's own body
/// (`access_context::current()`, `current_function()`, `current_class()`)
/// and `parent_of` a non-dependent alias declared there give either; `run`
/// checks that no other source has such an answer.
///
/// Checked of every answer on the way: each declaration in it is an entity
/// key, and no other reflection has the same answer, unmapped (an
/// annotation without an ordinal has no identity).
fn answers_holding_a_pattern(ast: &Ast) -> usize {
    let (mut changed, mut seen) = (0, HashMap::new());
    for raw in 1..=u32::try_from(ast.reflections.len()).unwrap() {
        let answer = ast.reflected_entity(ReflectionId::from_raw(raw).unwrap());
        let (d, template) = match answer {
            ReflectedEntity::Entity { entity, template } => (Some(entity), template),
            ReflectedEntity::Part { owner, .. } => (Some(owner), None),
            ReflectedEntity::Type(q) => {
                let t = ast.type_entity(q);
                for d in t.iter().flat_map(|t| [Some(t.entity), t.template]).flatten() {
                    assert_eq!(ast.entity_key(d), d, "{answer:?}");
                }
                (None, None)
            }
            _ => (None, None),
        };
        for d in [d, template].into_iter().flatten() {
            assert_eq!(ast.entity_key(d), d, "{answer:?}");
        }
        assert!(template.is_none_or(|t| ast.reflected_key(t) == t), "{answer:?}");
        if let Some(d) = d.filter(|&d| ast.reflected_key(d) != d) {
            changed += 1;
            let partial = matches!(answer, ReflectedEntity::Part { .. })
                && ast.partial_spec_info(d).is_some();
            assert!(partial || ast.described_template(d).is_some(), "{answer:?}");
        }
        let listed = match answer {
            ReflectedEntity::Part { part: ReflectedPart::Annotation { ordinal, .. }, .. } => {
                ordinal.is_some()
            }
            _ => true,
        };
        if listed && let Some(other) = seen.insert(answer, raw) {
            panic!("reflections {other} and {raw} both answer {answer:?}");
        }
    }
    changed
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

/// The reflection in the type `Gen<...>` of each variable `var`.
fn args(ast: &Ast, var: &str) -> Vec<ReflectionId> {
    let args = ast.decls.ids().filter_map(|d| {
        let n = ast.decls.get(d);
        let id = gen_arg(ast, n.ty().filter(|_| n.kind() == DeclKind::Var)?)?;
        (name(ast, d).rsplit("::").next() == Some(var)).then_some(id)
    });
    args.collect()
}

/// The reflection in the type `Gen<...>` of the only variable `var`.
fn arg(ast: &Ast, var: &str) -> ReflectionId {
    let found = args(ast, var);
    let [id] = found[..] else { panic!("{} variables {var}", found.len()) };
    id
}

/// The answer for the argument of the local variable `var` of a template,
/// which is not dependent: the template and its one instance have the same.
fn of_both(ast: &Ast, var: &str) -> ReflectedEntity {
    let found = args(ast, var);
    let [template, instance] = found[..] else { panic!("{} variables {var}", found.len()) };
    assert_eq!(template, instance, "{var}");
    ast.reflected_entity(template)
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
            assert!(t.is_named_by(u.ast.reflected_key(row)), "{var}");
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
        assert!(!ca.is_named_by(u.ast.reflected_key(row)));
    });
}

/// The templates every form below names.
const NAMED: &str = "template<class T> struct TO; template<class T> struct TO { TO(T); TO(); static int s; TO *self; };
  struct D : TO<int> { }; template<class T> using AT = TO<T>; template<class T> concept C = true; template<template<class> class> struct H { };
";

/// Every spelling that names a class template, one of its
/// specializations, an alias template or a concept, with what each row on
/// `TO`, `AT` or `C` names, in order: `template` (both `TO<int>` and
/// `TO<char>` through their template), one specialization, or `none`.
const FORMS: [(&str, &str); 39] = [
    ("struct B1 : TO<int> { };", "Base template"),
    ("struct B2 : D::TO { };", "Base TO<int>"),
    ("struct B3 : D::TO<int> { B3() : TO<int>() { } };", "Base template, MemInit template"),
    ("struct B4 : TO<int> { B4() : TO() { } };", "Base template, MemInit TO<int>"),
    ("int n1 = TO<int>::s;", "Nns template"),
    ("int n2 = D::TO::s;", "Nns TO<int>"),
    ("int n3 = D::TO<int>::s;", "Nns template"),
    ("template<> struct TO<char> { Gen<^^TO> *z; };", "SpecTarget template, Type TO<char>"),
    ("template struct TO<short>;", "SpecTarget template"),
    ("template<class T> struct TO<T &> { TO *self; };", "SpecTarget template, Type template"),
    ("struct F1 { friend struct TO<int>; };", "Elaborated template"),
    ("struct F2 { friend TO<int>; };", "Elaborated template"),
    ("struct F3 { friend D::TO; };", "Elaborated TO<int>"),
    ("struct F4 { friend struct D::TO; };", "Elaborated TO<int>"),
    ("struct F5 { template<class U> friend struct TO; };", "Elaborated template"),
    ("template<class T> struct TO;", "Elaborated template"),
    ("TO<int> t1;", "Template template"),
    ("D::TO<int> t2;", "Template template"),
    ("TO t3{1};", "Template template"),
    ("auto *t4 = new TO(1);", "Template template"),
    ("auto t5 = TO(1);", "Template template"),
    ("H<TO> t6;", "Template template"),
    ("D::TO t7;", "Type TO<int>"),
    ("Gen<^^D::TO> g1;", "Type TO<int>"),
    ("Gen<^^TO<int>> g2;", "Template template"),
    ("struct Z { struct Y : TO<int> { Gen<^^TO> *z; }; };", "Base template, Type TO<int>"),
    ("struct U1 : D { using D::TO; };", "UsingDecl TO<int>"),
    ("namespace q { using ::TO; }", "UsingDecl template"),
    // An inherited constructor, a destructor: functions, not the type.
    ("struct U2 : TO<int> { using TO<int>::TO; };", "Base template, Nns template, UsingDecl none"),
    ("void d(TO<int> *p) { p->~TO(); }", "Template template, Member none, Type TO<int>"),
    ("struct B5 : AT<int> { B5() : AT<int>() { } };", "Base AT, MemInit AT"),
    ("int n4 = AT<int>::s;", "Nns AT"),
    ("AT<int> t8;", "Template AT"),
    ("AT t9{1};", "Template AT"),
    ("H<AT> t10;", "Template AT"),
    ("template<class T> using AT = TO<T>;", "Template template, Redecl AT"),
    ("template<C T> struct K1 { };", "Concept C"),
    ("C auto k2 = 1;", "Concept C"),
    ("bool k3 = C<int>;", "Concept C"),
];

const FORM_ARGS: &str = "extern Gen<^^TO<int>> ti; extern Gen<^^TO<char>> tc; extern Gen<^^TO> tt;
extern Gen<^^AT<int>> ai; extern Gen<^^AT> at; extern Gen<^^C> co;
";

fn forms() -> String {
    let lines = FORMS.map(|(line, _)| line).join("\n");
    format!("{lines}\n{FORM_ARGS}")
}

/// What the rows on `TO`, `AT` and `C` in the one line `line` of the
/// program name: the public comparison, with every answer it can match.
fn names_in(ast: &Ast, sm: &SourceManager, line: &str) -> String {
    let ty = |var| type_of(ast, var).unwrap();
    let (int, char, alias) = (ty("ti"), ty("tc"), ty("ai"));
    let [to, at, concept] = ["tt", "at", "co"].map(|var| entity(ast, var).0);
    let mut out = Vec::new();
    for (_, row) in ast.written_refs.iter() {
        let span = Span::new(sm.spelling_loc(row.range.lo), sm.spelling_loc(row.range.hi));
        let Some((file, lo, hi)) = sm.editable_file_range(span) else { continue };
        let (text, lo, hi) = (sm.text(file), lo as usize, hi as usize);
        let start = text[..lo].rfind('\n').map_or(0, |i| i + 1);
        if text[start..].lines().next() != Some(line) || !["TO", "AT", "C"].contains(&&text[lo..hi])
        {
            continue;
        }
        let key = ast.reflected_key(row.entity.expect("a resolved name"));
        let is = [int.is_named_by(key), char.is_named_by(key), key == to];
        let who = match is {
            [true, true, true] => "template",
            [true, false, false] => "TO<int>",
            [false, true, false] => "TO<char>",
            [false, false, false] if alias.is_named_by(key) && key == at => "AT",
            [false, false, false] if key == concept => "C",
            [false, false, false] => "none",
            _ => panic!("{line}: {is:?}"),
        };
        out.push(format!("{:?} {who}", row.role));
    }
    out.join(", ")
}

fn check_forms(ast: &Ast, sm: &SourceManager) {
    let got = FORMS.map(|(line, _)| (line, names_in(ast, sm, line)));
    assert_eq!(got, FORMS.map(|(line, want)| (line, want.to_owned())));
}

/// The one row rule for types, over every form: neither the role nor
/// `found` says whether a row has the template or the specialization, so
/// `is_named_by` asks both.
#[test]
fn every_form_of_a_type_name_matches_its_type() {
    parse("forms", &format!("{NAMED}{}", forms()), |u| {
        check_forms(u.ast, u.sm);
        // The injected name inside the primary template.
        let line = NAMED.lines().next().unwrap();
        assert_eq!(names_in(u.ast, u.sm, line), "Redecl template, Type template");
    });
}

#[test]
fn every_form_from_a_restored_pch() {
    let header = format!("{PRELUDE}{NAMED}{}", forms());
    restored(&scratch("forms-pch"), &header, check_forms);
}

/// The forms written in the importer, over the imported templates.
#[test]
fn every_form_in_an_importer() {
    let dir = scratch("forms-importer");
    std::fs::write(dir.join("meta.h"), META).unwrap();
    let named = NAMED.replace('\n', " ");
    let unit = format!(
        "module;\n#include \"meta.h\"\nexport module k;\n\
         export template<std::meta::info R> struct Gen {{ }};\nexport extern \"C++\" {{ {named} }}\n"
    );
    std::fs::write(dir.join("k.cppm"), unit).unwrap();
    kiln(&dir, &["--precompile", "k.cppm", "-o", "k.pcm"]);
    let user = format!("import k;\n{}", forms());
    run(&dir, &["-fmodule-file=k=k.pcm"], &user, false, |fe| check_forms(fe.ast, fe.sm));
}

/// The row of a redeclaration or friend declaration of a template has the
/// template's pattern as its entity: `reflected_key` answers the template.
/// A row that targets a specialization has the template itself.
#[test]
fn rows_of_a_template_declaration_name_the_template() {
    let src = "template<class T> struct TO; template<class T> void ft(T); template<class T> void fg(T);
struct S { template<class T> static int sv; template<class T> void sm(T); }; template<class T> int vt = 0; template<class T> using AT = T;
Gen<^^TO> to; Gen<^^ft> f; Gen<^^S::sv> sv; Gen<^^S::sm> sm; Gen<^^AT> at; Gen<^^ft<char>> fc; Gen<^^vt<char>> vc;
struct F { template<class U> friend struct TO; };
struct G { template<class U> friend void ft(U); };
template<class T> struct TO { };
template<class T> void ft(T) { }
template<class T> int S::sv = 0;
template<class T> void S::sm(T) { }
template<class T> using AT = T;
template<> void ft<short>(short);
template void ft<int>(int);
struct E { friend void ft<long>(long); };
template<> int vt<short> = 1;
";
    parse("patterns", src, |u| {
        for (var, marker, word, role, pattern) in [
            ("to", "friend struct TO;", "TO", RefRole::Elaborated, true),
            ("to", "struct TO { };", "TO", RefRole::Redecl, true),
            ("f", "friend void ft(U)", "ft", RefRole::Elaborated, false),
            ("f", "void ft(T) { }", "ft", RefRole::Redecl, true),
            ("sv", "S::sv = 0", "sv", RefRole::Redecl, true),
            ("sm", "S::sm(T) { }", "sm", RefRole::Redecl, true),
            ("at", "\ntemplate<class T> using AT", "AT", RefRole::Redecl, true),
        ] {
            let row = u.row_entity(marker, word, role);
            let (template, none) = entity(u.ast, var);
            assert_eq!((u.ast.reflected_key(row), none), (template, None), "{marker}");
            assert_eq!(u.ast.entity_key(row) != template, pattern, "{marker}: the pattern");
        }
        for (var, marker, word, role) in [
            ("fc", "void ft<short>", "ft", RefRole::SpecTarget),
            ("fc", "template void ft<int>", "ft", RefRole::SpecTarget),
            ("fc", "friend void ft<long>", "ft", RefRole::Elaborated),
            ("vc", "int vt<short>", "vt", RefRole::SpecTarget),
        ] {
            let row = u.row(marker, word, role);
            let key = u.ast.reflected_key(row.entity.unwrap());
            assert_eq!((entity(u.ast, var).1, row.found), (Some(key), None), "{marker}");
        }
    });
}

/// A row inside or on a partial specialization names the template: of a
/// class template, of a member class template and of a variable template.
#[test]
fn rows_of_a_partial_specialization_name_the_template() {
    let src = "template<class T> struct TO { }; template<class T> struct TO<T *> { TO *in1; };
struct O { template<class T> struct M; }; template<class T> struct O::M { }; template<class T> struct O::M<T *> { M *in2; };
template<class A> struct W { template<class T> struct N { }; template<class T> struct N<T *> { N *in3; }; };
struct S { template<class T> static int sv; template<class T> static int sv<T *>; };
template<class T> int S::sv = 0; template<class T> int S::sv<T *> = 1;
Gen<^^TO> to; Gen<^^O::M> m; Gen<^^S::sv> sv; Gen<^^TO<int *>> ti; Gen<^^O::M<int *>> mi; Gen<^^W<int>::N<int *>> ni;
";
    parse("partials", src, |u| {
        let row = |marker, word| u.row_entity(marker, word, RefRole::Type);
        for (var, ty, marker, word) in [("to", "ti", "TO *in1", "TO"), ("m", "mi", "M *in2", "M")] {
            let (template, row) = (entity(u.ast, var).0, row(marker, word));
            assert!(u.ast.partial_spec_info(row).is_some(), "{marker}");
            assert_eq!(u.ast.reflected_key(row), template, "{marker}");
            assert!(type_of(u.ast, ty).unwrap().is_named_by(u.ast.reflected_key(row)));
        }
        // In a pattern the template is the pattern's own.
        let n = u.ast.reflected_key(row("N *in3", "N"));
        assert_eq!(u.ast.decls.get(n).kind(), DeclKind::ClassTemplate);
        assert!(!type_of(u.ast, "ni").unwrap().is_named_by(n));
        let mut rows = 0;
        for (_, r) in u.ast.written_refs.iter() {
            let named = r.entity.filter(|&d| name(u.ast, d).starts_with("S::sv"));
            if let Some(d) = named.filter(|_| r.role != RefRole::Template) {
                rows += 1;
                assert_eq!(u.ast.reflected_key(d), entity(u.ast, "sv").0, "{:?}", r.role);
            }
        }
        assert!(rows >= 3, "{rows} rows on `sv`");
    });
}

/// The type of the injected name inside a template (`TO *in1;`) is the
/// pattern's or the partial specialization's own. No `^^` gives it, but
/// `type_entity` takes any type.
#[test]
fn a_patterns_own_type_is_named_by_its_row() {
    let src =
        "template<class T> struct TO { TO *in1; }; template<class T> struct TO<T *> { TO *in2; };
struct O { template<class T> struct M { M *in3; }; };
template<class A> struct W { template<class T> struct N { N *in4; }; };
TO<int> c1; O::M<int> c2; W<int>::N<int> c3; Gen<^^TO> to; Gen<^^O::M> m; Gen<^^TO<int>> ti;
";
    parse("own-type", src, |u| {
        let key = |marker, word, role| u.ast.reflected_key(u.row_entity(marker, word, role));
        // The type of the member `field` of the class its row names.
        let own = |marker: &str, word, field: &str| {
            let class = u.row_entity(marker, word, RefRole::Type);
            let mut fields = u.ast.decls.ids().filter(|&d| {
                let n = u.ast.decls.get(d);
                n.kind() == DeclKind::Field
                    && n.ctx() == Some(class)
                    && name(u.ast, d).ends_with(field)
            });
            let ty = u.ast.decls.get(fields.next().expect("the member")).ty().unwrap();
            assert_eq!(fields.next(), None, "{field}");
            let ty = u.ast.types.pointee_sugared(ty).unwrap();
            (class, u.ast.type_entity(ty).expect("the class"))
        };
        let (to, m) = (entity(u.ast, "to").0, entity(u.ast, "m").0);
        for (marker, word, field, template) in [
            ("TO *in1", "TO", "in1", Some(to)),
            ("TO *in2", "TO", "in2", Some(to)),
            ("M *in3", "M", "in3", Some(m)),
            ("N *in4", "N", "in4", None),
        ] {
            let (class, own) = own(marker, word, field);
            let row = key(marker, word, RefRole::Type);
            assert_eq!(own.entity, class, "{field}");
            assert!(own.is_named_by(row), "{field}: its own row, {own:?}");
            assert_eq!(own.template, Some(template.unwrap_or(row)), "{field}");
            assert_eq!(own.is_named_by(to), template == Some(to), "{field}");
            let c1 = key("TO<int> c1", "TO", RefRole::Template);
            assert_eq!(own.is_named_by(c1), template == Some(to), "{field}");
        }
        assert_eq!(key("M<int> c2", "M", RefRole::Template), m);
        // `N` of the pattern `W` and `N` of `W<int>` are two templates.
        let c3 = key("N<int> c3", "N", RefRole::Template);
        assert_ne!(c3, key("N *in4", "N", RefRole::Type));
        // The three types of `TO` stay apart.
        let ids = [own("TO *in1", "TO", "in1").1, own("TO *in2", "TO", "in2").1];
        assert_ne!(ids[0].entity, ids[1].entity);
        assert!(!ids.contains(&type_of(u.ast, "ti").unwrap()));
    });
}

/// A template's pattern gets into an answer for example from what is
/// current in the template's own body, here the scope of
/// `access_context::current()`; no `^^` gives it (`in1`, `dep`). To compare
/// such an `entity` or `owner` with a row, both go through `reflected_key`.
#[test]
fn a_scope_inside_a_template_is_the_pattern() {
    let src = "template<class T> void ft(int p) { Gen<access_context::current().scope_()> g1;
  Gen<parameters_of(access_context::current().scope_())[0]> g2; (void)p; Gen<^^ft> in1; }
struct O { template<class T> void m(int q) { Gen<access_context::current().scope_()> g3; } };
template<class T> struct W { static Gen<access_context::current().scope_()> g4; static Gen<^^W> dep; };
template<class T> struct W<T *> { static Gen<access_context::current().scope_()> g5; };
template<class T> [[=1]] void an() { Gen<annotations_of(access_context::current().scope_())[0]> g6; }
Gen<^^ft> t1; Gen<^^O::m> t3; Gen<^^W> t4; Gen<^^an> t6;
";
    parse("scope", src, |u| {
        assert_eq!(answers_holding_a_pattern(u.ast), 5, "three scopes, a parameter, an annotation");
        let template = |var| entity(u.ast, var).0;
        assert_eq!(template("in1"), template("t1"));
        let dep = u.ast.decls.ids().find(|&d| name(u.ast, d) == "W::dep").unwrap();
        assert_eq!(gen_arg(u.ast, u.ast.decls.get(dep).ty().unwrap()), None, "dependent");
        for (var, t) in [("g1", "t1"), ("g3", "t3")] {
            let (e, _) = entity(u.ast, var);
            assert_ne!(e, template(t), "{var}: `^^` of the template is another reflection");
            assert_eq!(u.ast.reflected_key(e), template(t), "{var}");
        }
        for var in ["g4", "g5"] {
            assert!(type_of(u.ast, var).unwrap().is_named_by(template("t4")), "{var}");
        }
        for (var, t) in [("g2", "t1"), ("g6", "t6")] {
            let ReflectedEntity::Part { owner, .. } = of(u.ast, var) else { panic!("{var}") };
            assert_eq!(u.ast.reflected_key(owner), template(t), "{var}");
        }
        let p = u.row_entity("(void)p", "p", RefRole::Expr);
        let ReflectedEntity::Part { owner, part } = of(u.ast, "g2") else { panic!() };
        let i = u.ast.decls.param(p).unwrap().index;
        assert_eq!(part, ReflectedPart::Param(i.into()));
        let f = u.ast.decls.get(p).ctx().unwrap();
        assert_eq!(u.ast.reflected_key(f), u.ast.reflected_key(owner));
    });
}

/// `current_function()` and `current_class()` give a pattern and a partial
/// specialization too, not only the scope of `access_context::current()`.
#[test]
fn what_is_current_inside_a_template_is_the_pattern() {
    let src = "template<class T> void ft(int p) { Gen<current_function()> cf; Gen<parameters_of(current_function())[0]> cp; }
template<class T> struct W { };
template<class T> struct [[=1]] W<T *> { void g() { Gen<annotations_of(current_class())[0]> pa; } };
Gen<^^ft> t; Gen<^^W> w;
";
    parse("current", src, |u| {
        assert_eq!(answers_holding_a_pattern(u.ast), 3);
        let (pattern, of) = entity(u.ast, "cf");
        assert_eq!(of, None);
        assert_eq!(u.ast.described_template(pattern), Some(entity(u.ast, "t").0));
        assert_eq!(u.ast.reflected_key(pattern), entity(u.ast, "t").0);
        assert_eq!(part(u.ast, "cp"), (pattern, ReflectedPart::Param(0)));
        let (owner, annotation) = part(u.ast, "pa");
        let first = ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal: Some(0) };
        assert_eq!(annotation, first);
        assert!(u.ast.partial_spec_info(owner).is_some());
        assert_eq!(u.ast.reflected_key(owner), entity(u.ast, "w").0);
    });
}

/// `parent_of` a non-dependent alias declared in a function template is
/// the pattern, also outside the body (`o`); `parent_of` a dependent one
/// is the instance.
#[test]
fn the_parent_of_an_alias_in_a_function_template() {
    let src = "template<class T> void ft(int p) { using LX = int; Gen<parent_of(^^LX)> pl; Gen<parameters_of(parent_of(^^LX))[0]> pp;
  using LY = T; Gen<parent_of(^^LY)> py; }
template void ft<int>(int);
template<class T> consteval info gx(int p) { using LY = int; return ^^LY; }
Gen<^^ft> t; Gen<^^ft<int>> ti; Gen<^^gx> g; Gen<parent_of(gx<int>(0))> o;
";
    parse("parent-function", src, |u| {
        assert_eq!(answers_holding_a_pattern(u.ast), 3, "pl, pp, o");
        let ReflectedEntity::Entity { entity: pattern, template: None } = of_both(u.ast, "pl")
        else {
            panic!()
        };
        let t = entity(u.ast, "t").0;
        assert_eq!(u.ast.described_template(pattern), Some(t));
        assert_eq!(u.ast.reflected_key(pattern), t);
        let first = ReflectedEntity::Part { owner: pattern, part: ReflectedPart::Param(0) };
        assert_eq!(of_both(u.ast, "pp"), first);
        // The other side: the instance, unchanged.
        assert_eq!(entity(u.ast, "py"), (entity(u.ast, "ti").0, Some(t)));
        let instance = entity(u.ast, "py").0;
        assert_eq!(u.ast.reflected_key(instance), instance);
        let (pattern, of) = entity(u.ast, "o");
        assert_eq!(of, None);
        assert_eq!(u.ast.described_template(pattern), Some(entity(u.ast, "g").0));
        assert_eq!(u.ast.reflected_key(pattern), entity(u.ast, "g").0);
    });
}

/// The same in a class template: the owner of an annotation of the parent
/// is the pattern (`b`) or the partial specialization (`nd`).
#[test]
fn the_parent_of_an_alias_in_a_class_template() {
    let src = "template<class T> struct [[=7]] W { using X = int; void g() { Gen<annotations_of(parent_of(^^X))[0]> b; } };
template<class T> struct [[=1]] W<T *> { using X = int; void g() { Gen<annotations_of(parent_of(^^X))[0]> nd; }
  using Y = T; void h() { Gen<parent_of(^^Y)> y; Gen<annotations_of(parent_of(^^Y))[0]> yn; } };
template struct W<int *>;
Gen<^^W> w; Gen<^^W<int *>> wi;
";
    parse("parent-class", src, |u| {
        assert_eq!(answers_holding_a_pattern(u.ast), 2, "b, nd");
        let w = entity(u.ast, "w").0;
        let first = ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal: Some(0) };
        let (pattern, annotation) = part(u.ast, "b");
        assert_eq!(annotation, first);
        assert_eq!(u.ast.described_template(pattern), Some(w));
        assert!(u.ast.partial_spec_info(pattern).is_none());
        assert_eq!(u.ast.reflected_key(pattern), w);
        let ReflectedEntity::Part { owner, part: annotation } = of_both(u.ast, "nd") else {
            panic!()
        };
        assert_eq!(annotation, first);
        assert!(u.ast.partial_spec_info(owner).is_some());
        assert_ne!(u.ast.reflected_key(owner), owner);
        assert_eq!(u.ast.reflected_key(owner), w);
        // The other side: the instance, unchanged.
        let instance = type_of(u.ast, "y").unwrap();
        assert_eq!(Some(instance), type_of(u.ast, "wi"));
        assert_eq!(name(u.ast, instance.entity), "W<int *>");
        assert_eq!(part(u.ast, "yn"), (instance.entity, first));
        assert_eq!(u.ast.reflected_key(instance.entity), instance.entity);
    });
}

/// The two keys in the answer for a pattern's own type. The type refers to
/// the declaration that defines the class, and that is not the entity's
/// key when a friend declared the template first (`Ft`, the partial
/// specialization of `Ft` for its template only) or when the pattern or the
/// partial specialization was declared before (`Q`, `N`).
#[test]
fn a_patterns_own_type_is_keyed() {
    let src = "template<class T> struct X { template<class U> friend struct Ft; }; template<class U> struct Ft { Ft *in1; };
template<class U> struct Ft<U *> { Ft *in2; };
template<class T> struct Q; template<class T> struct Q<T *>; template<class T> struct Q<T *> { Q *in3; }; template<class T> struct Q { Q *in4; };
template<class A> struct W { template<class T> struct N { }; }; template<> template<class T> struct W<short>::N { N *in5; };
Gen<^^Ft> f; Gen<^^Q> q; Gen<^^W<short>::N> n;
";
    parse("own-type-keys", src, |u| {
        let ast = u.ast;
        for (field, marker, var, entity_moves, template_moves) in [
            ("in1", "Ft *in1", "f", true, true),
            ("in2", "Ft *in2", "f", false, true),
            ("in3", "Q *in3", "q", true, false),
            ("in4", "Q *in4", "q", true, true),
            ("in5", "N *in5", "n", true, true),
        ] {
            let d = ast.decls.ids().find(|&d| name(ast, d).ends_with(field)).unwrap();
            let ty = ast.types.pointee_sugared(ast.decls.get(d).ty().unwrap()).unwrap();
            let class = ast.types.as_record(ty).unwrap();
            let own = ast
                .described_template(class)
                .unwrap_or_else(|| ast.partial_spec_info(class).unwrap().1.template);
            // The case is one where the key is another declaration.
            assert_eq!(ast.entity_key(class) != class, entity_moves, "{field}");
            assert_eq!(ast.entity_key(own) != own, template_moves, "{field}");
            let t = ast.type_entity(ty).unwrap();
            let template = entity(ast, var).0;
            assert_eq!((t.entity, t.template), (ast.entity_key(class), Some(template)), "{field}");
            let row = u.row_entity(marker, marker.split(' ').next().unwrap(), RefRole::Type);
            assert!(t.is_named_by(ast.reflected_key(row)), "{field}");
        }
    });
}

/// Which dependent types name something: an alias, the
/// injected-class-name, and a member or local class or enumeration do;
/// the class's own template-id (`d4`) and a member of a member class
/// named through it (`e7`) do not.
#[test]
fn dependent_types() {
    let src = "template<class T> struct TO { }; template<class T> using AT = TO<T>;
template<class T> struct V { using X = T; T *d1; typename T::x *d2; TO<T> *d3; V<T> *d4; AT<T> *d5; X *d6; V *d7;
  struct N { struct NN { }; NN *n1; }; enum E { }; struct Fwd;
  N *e1; const N *e2; typename V<T>::N *e3; E *e4; Fwd *e5; typename V<T *>::N *e6; typename N::NN *e7; };
template<class T> void ft() { struct L { }; enum LE { }; L *l1; LE *l2; }
";
    parse("dependent", src, |u| {
        for (var, want) in [
            ("d1", None),
            ("d2", None),
            ("d3", None),
            ("d4", None),
            ("d5", Some("AT")),
            ("d6", Some("V::X")),
            ("d7", Some("V")),
            ("e1", Some("V::N")),
            ("e2", Some("V::N")),
            ("e3", Some("V::N")),
            ("e4", Some("V::E")),
            ("e5", Some("V::Fwd")),
            ("e6", None),
            ("n1", Some("V::N::NN")),
            // `N` can be explicitly specialized.
            ("e7", None),
            ("l1", Some("L")),
            ("l2", Some("LE")),
        ] {
            let mut named =
                u.ast.decls.ids().filter(|&d| name(u.ast, d).rsplit("::").next() == Some(var));
            let d = named.next().unwrap();
            assert_eq!(named.next(), None, "{var}");
            let ty = u.ast.types.pointee_sugared(u.ast.decls.get(d).ty().unwrap()).unwrap();
            let got = u.ast.type_entity(ty).map(|t| name(u.ast, t.entity));
            assert_eq!(got.as_deref(), want, "{var}");
        }
    });
}

/// One attribute before several declarators: outside a template one
/// annotation, owned by the first declarator's entity; in an instance one
/// for each declarator, owned by its entity.
#[test]
fn an_attribute_of_several_declarators_in_an_instance() {
    let src = "struct N { [[=1]] int a, b; };
template<class T> struct C { [[=1]] T a, b; [[=2]] void f(), g(); [[=3]] static inline T s{}, t{}; [[=4]] typedef T X, Y; };
template<class T> void lf() { [[=5]] T p{}, q{}; Gen<^^p> p1; Gen<^^q> q1; Gen<annotations_of(^^p)[0]> pn; Gen<annotations_of(^^q)[0]> qn; }
template void lf<int>();
Gen<^^N::a> na1; Gen<annotations_of(^^N::a)[0]> nan; Gen<annotations_of(^^N::b)[0]> nbn;
Gen<^^C<int>::a> a1; Gen<annotations_of(^^C<int>::a)[0]> an; Gen<^^C<int>::b> b1; Gen<annotations_of(^^C<int>::b)[0]> bn;
Gen<^^C<int>::f> f1; Gen<annotations_of(^^C<int>::f)[0]> fn; Gen<^^C<int>::g> g1; Gen<annotations_of(^^C<int>::g)[0]> gn;
Gen<^^C<int>::s> s1; Gen<annotations_of(^^C<int>::s)[0]> sn; Gen<^^C<int>::t> t1; Gen<annotations_of(^^C<int>::t)[0]> tn;
Gen<^^C<int>::X> x1; Gen<annotations_of(^^C<int>::X)[0]> xn; Gen<^^C<int>::Y> y1; Gen<annotations_of(^^C<int>::Y)[0]> yn;
";
    parse("declarators", src, |u| {
        let annotation = ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal: Some(0) };
        let declarator = |var: &str| match of(u.ast, var) {
            ReflectedEntity::Type(t) => u.ast.type_entity(t).unwrap().entity,
            _ => entity(u.ast, var).0,
        };
        assert_eq!(arg(u.ast, "nan"), arg(u.ast, "nbn"), "one annotation");
        assert_eq!(part(u.ast, "nan"), (declarator("na1"), annotation));
        for (first, second) in [("a", "b"), ("f", "g"), ("s", "t"), ("x", "y"), ("p", "q")] {
            let declarators = [first, second].map(|d| declarator(&format!("{d}1")));
            assert_ne!(declarators[0], declarators[1]);
            let parts = [first, second].map(|d| part(u.ast, &format!("{d}n")));
            assert_eq!(parts, declarators.map(|d| (d, annotation)), "{first}, {second}");
        }
    });
}

/// A non-dependent typedef in a template: in the body `^^` names the
/// template's own declaration, that of an instance too, so its annotation
/// is the template's one, owned by the first declarator. A dependent one
/// is the instance's.
#[test]
fn an_attribute_of_a_non_dependent_typedef_in_a_template() {
    let src = "template<class T> void lf() { [[=9]] typedef int LX, LY; Gen<^^LX> lx1; Gen<^^LY> ly1; Gen<annotations_of(^^LX)[0]> lxn; Gen<annotations_of(^^LY)[0]> lyn; }
template void lf<int>();
template<class T> void ld() { [[=9]] typedef T DX, DY; Gen<^^DX> dx1; Gen<^^DY> dy1; Gen<annotations_of(^^DX)[0]> dxn; Gen<annotations_of(^^DY)[0]> dyn; }
template void ld<int>();
Gen<^^lf> l; Gen<^^lf<int>> li; Gen<^^ld<int>> di;
";
    parse("typedef-declarators", src, |u| {
        let annotation = ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal: Some(0) };
        let alias = |answer| match answer {
            ReflectedEntity::Type(t) => u.ast.type_entity(t).unwrap().entity,
            other => panic!("{other:?}"),
        };
        let function = |d: DeclId| u.ast.decls.get(d).ctx().unwrap();
        let [x, y] = ["lx1", "ly1"].map(|var| alias(of_both(u.ast, var)));
        assert_ne!(x, y);
        assert_eq!(u.ast.described_template(function(x)), Some(entity(u.ast, "l").0));
        assert_ne!(function(x), entity(u.ast, "li").0);
        assert_eq!(args(u.ast, "lxn"), args(u.ast, "lyn"), "one annotation");
        for var in ["lxn", "lyn"] {
            let got = of_both(u.ast, var);
            assert_eq!(got, ReflectedEntity::Part { owner: x, part: annotation }, "{var}");
        }
        let [x, y] = ["dx1", "dy1"].map(|var| alias(of(u.ast, var)));
        assert_ne!(x, y);
        assert_eq!(function(x), entity(u.ast, "di").0);
        assert_eq!(part(u.ast, "dxn"), (x, annotation));
        assert_eq!(part(u.ast, "dyn"), (y, annotation));
    });
}

/// A namespace alias declared again is another declaration: two answers,
/// and each row joins the one that lookup found there.
#[test]
fn a_namespace_alias_declared_again() {
    let src = "namespace n { inline constexpr int v = 0; }
namespace al = n; constexpr info r1 = ^^al; Gen<r1> first; int u1 = al::v;
namespace al = n; constexpr info r2 = ^^al; Gen<r2> second; int u2 = al::v;
";
    parse("alias-again", src, |u| {
        let [first, second] = ["first", "second"].map(|var| entity(u.ast, var));
        assert_ne!(first, second);
        for (marker, answer, other) in [("u1 = al", first, second), ("u2 = al", second, first)] {
            let row = u.ast.reflected_key(u.row_entity(marker, "al", RefRole::Nns));
            assert_eq!((row, None), answer, "{marker}");
            assert_ne!((row, None), other, "{marker}");
        }
    });
}

/// A class template and its partial specializations: their bases and
/// annotations are different parts by the `owner` of the answer, and only
/// by that. `reflected_key`, which is for a comparison with a row, gives
/// all of them the template.
#[test]
fn parts_of_partial_specializations_differ_by_the_unmapped_owner() {
    let src = "struct B { }; struct B2 { };
template<class T> struct [[=1]] W : B { void f() { constexpr info c = parent_of(access_context::current().scope_()); Gen<bases_of(c, uc)[0]> b0; Gen<annotations_of(c)[0]> a0; } };
template<class T> struct [[=1]] W<T *> : B { void f() { constexpr info c = parent_of(access_context::current().scope_()); Gen<bases_of(c, uc)[0]> b1; Gen<annotations_of(c)[0]> a1; } };
template<class T> struct [[=1]] W<T &> : B2 { void f() { constexpr info c = parent_of(access_context::current().scope_()); Gen<bases_of(c, uc)[0]> b2; Gen<annotations_of(c)[0]> a2; } };
Gen<^^W> w;
";
    parse("partial-parts", src, |u| {
        let w = entity(u.ast, "w").0;
        let annotation = ReflectedPart::Annotation { on: AnnotatedPlace::Entity, ordinal: Some(0) };
        for (vars, want) in
            [(["b0", "b1", "b2"], ReflectedPart::Base(0)), (["a0", "a1", "a2"], annotation)]
        {
            let parts = vars.map(|var| part(u.ast, var));
            assert_eq!(parts.map(|(_, p)| p), [want; 3]);
            let [primary, pointer, reference] = parts.map(|(owner, _)| owner);
            assert!(primary != pointer && primary != reference && pointer != reference);
            assert_eq!(u.ast.described_template(primary), Some(w));
            assert!([pointer, reference].iter().all(|&d| u.ast.partial_spec_info(d).is_some()));
            assert_eq!(parts.map(|(owner, _)| u.ast.reflected_key(owner)), [w; 3]);
        }
    });
}

/// The keys inside a type's answer: a class template that a friend
/// declared first, and an alias declared twice.
#[test]
fn a_types_template_and_alias_are_entity_keys() {
    let src = "template<class T> struct X { template<class U> friend struct Ft; }; template<class U> struct Ft { };
Gen<^^Ft<int>> a; Gen<^^Ft> b; void control() { Ft<int> y; }
struct S { }; typedef S TS; typedef S TS; TS tsv; Gen<^^TS> g;
";
    parse("type-keys", src, |u| {
        let a = type_of(u.ast, "a").unwrap();
        let ft = entity(u.ast, "b").0;
        let row = u.row_entity("Ft<int> y", "Ft", RefRole::Template);
        assert_ne!(ft, u.ast.first(row), "the key is not the first declaration of the chain");
        assert_eq!(a.template, Some(ft));
        assert_eq!(u.ast.reflected_key(row), ft);
        assert!(a.is_named_by(ft));
        // `tsv` is written after the second declaration of `TS`.
        let tsv = u.ast.decls.ids().find(|&d| name(u.ast, d) == "tsv").unwrap();
        let ts = u.ast.type_entity(u.ast.decls.get(tsv).ty().unwrap());
        assert_eq!(ts, type_of(u.ast, "g"));
    });
}

/// A type with written sugar (not a reflection's) names what it names
/// under it.
#[test]
fn type_entity_looks_through_written_sugar() {
    let src = "namespace n { struct S { }; using A = S; template<class T> using AT = T; }
using n::S; using n::A;
n::S v1; S v2; struct S v3; const S v4{}; n::A v5; A v6; const A v7{}; n::AT<S> v8; S (v9);
n::A (*p1); __attribute__((address_space(1))) n::A *p2; template<class T> struct W { T sub; }; W<S> w; template<class T> using P = T *; P<n::A> p3;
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
            name(u.ast, u.ast.type_entity(t).unwrap().entity)
        };
        for v in ["v1", "v2", "v3", "v4", "v9", "W<S>::sub"] {
            assert_eq!(of(v), "n::S", "{v}");
        }
        for v in ["v5", "v6", "v7", "p1", "p2"] {
            assert_eq!(of(v), "n::A", "{v}");
        }
        assert_eq!(of("v8"), "n::AT");
        // A substituted template parameter keeps the alias it stands for.
        let p3 = u.ast.decls.ids().find(|&d| name(u.ast, d) == "p3").unwrap();
        let a = u.ast.types.pointee_sugared(u.ast.decls.get(p3).ty().unwrap()).unwrap();
        assert_eq!(name(u.ast, u.ast.type_entity(a).unwrap().entity), "n::A");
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
            assert!(ast.type_entity(t).is_some_and(|t| t.is_named_by(entity)), "{var}");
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

/// The annotations of a base-specifier are kept under the class's first
/// declaration, which is not the definition here.
#[test]
fn an_annotated_base_of_a_class_declared_before() {
    let src = "struct B { }; struct D; struct D : [[=5]] B { };
Gen<annotations_of(bases_of(^^D, uc)[0])[0]> a;
";
    parse("annotated-base", src, |u| {
        let on = AnnotatedPlace::Base(0);
        let want = ReflectedPart::Annotation { on, ordinal: Some(0) };
        assert_eq!(part(u.ast, "a").1, want);
    });
}

/// An explicit specialization replaces the annotation of a parameter by a
/// new one: the earlier reflection has no ordinal, though the parameter
/// has annotations.
#[test]
fn a_replaced_parameter_annotation_has_no_ordinal() {
    let src = "template<class T> void sp([[=17]] T, int);
constexpr info early = annotations_of(parameters_of(^^sp<char>)[0])[0];
template<> void sp<char>([[=18]] char, [[=19]] int);
Gen<early> gone; Gen<annotations_of(parameters_of(^^sp<char>)[0])[0]> a0; Gen<annotations_of(parameters_of(^^sp<char>)[0])[1]> a1;
";
    parse("replaced", src, |u| {
        let on = AnnotatedPlace::Param(0);
        for (var, ordinal) in [("gone", None), ("a0", Some(0)), ("a1", Some(1))] {
            assert_eq!(part(u.ast, var).1, ReflectedPart::Annotation { on, ordinal }, "{var}");
        }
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

/// Precompiles `header`, restores the snapshot in this process and gives
/// `check` the finished tree of a unit that adds one declaration to it.
fn restored(dir: &Path, header: &str, check: impl FnOnce(&Ast, &SourceManager)) {
    std::fs::write(dir.join("meta.h"), META).unwrap();
    std::fs::write(dir.join("k.h"), header).unwrap();
    let flags =
        ["-fkiln-written-refs", "-fkiln-pch-snapshot", "-x", "c++-header", "k.h", "-o", "k.pch"];
    kiln(dir, &flags);
    let pch = std::fs::read(dir.join("k.pch")).unwrap();
    let layout = kiln_driver::pch_fuzz::layout(&pch).expect("pch layout");
    let section = &pch[layout.snapshot().expect("snapshot section")];
    let start = kiln_driver::pch_fuzz::lookup_log_range(section).expect("lookup log range").end;
    let mut r = kiln_snap::Reader::new(&section[start..]);
    let sm: SourceManager = r.get().expect("SourceManager");
    sm.set_work_dir(WorkDir::at(dir).unwrap());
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
    assert_eq!(answers_holding_a_pattern(&tu.ast), 0);
    check(&tu.ast, &sm);
}

#[test]
fn every_kind_from_a_restored_pch() {
    restored(&scratch("every-pch"), &header(), |ast, _| {
        assert_eq!(every_answer(ast), EVERY_ANSWER);
        every_operand_matches(ast);
    });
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
            let mut seen = HashMap::new();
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
                type_of(u.ast, "a").unwrap().entity,
                type_of(u.ast, "b").unwrap().entity,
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
