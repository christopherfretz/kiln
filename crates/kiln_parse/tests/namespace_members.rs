//! Per-opening namespace members and lexical context (WP-3874, spec/ast.md):
//! `Arena::members(opening)` lists exactly the declarations written in that
//! opening, in order, and `Arena::lexical_ctx(d)` of a declaration (including
//! a definition that redeclares an earlier declaration) is the opening that
//! directly contains it.

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse(src: &str) -> Ast {
    parse_with_errors(src, ParseOptions::default().clang_compat, 0)
}

fn parse_with_errors(src: &str, clang_compat: u32, errors: u32) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { clang_compat, decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), errors, "unexpected error count for:\n{src}");
    tu.ast
}

fn parse_module(
    src: &str,
    record: bool,
    files: Vec<(String, std::path::PathBuf)>,
) -> (kiln_parse::ParsedTu, Option<kiln_pp::bmi::Capsule>, Vec<Option<String>>) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cppm", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions {
        std: kiln_lex::Std::Cxx20,
        decl_extents: true,
        record_image: record,
        ..ParseOptions::default()
    };
    let mut ppo = kiln_pp::PpOptions::new(opts.std);
    ppo.parser_pragmas = true;
    ppo.modules = Some(kiln_pp::ModuleOptions {
        module_files: files,
        record,
        image: true,
        ..kiln_pp::ModuleOptions::default()
    });
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let target = Target::for_arch(Arch::X86_64);
    let (tu, mut pp) = kiln_parse::parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target,
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0, "unexpected parse/sema errors for:\n{src}");
    let imports = pp.image_imports().iter().map(|i| i.replayed.clone()).collect();
    (tu, pp.take_capsule(), imports)
}

fn find_namespaces(ast: &Ast, name: &str) -> Vec<DeclId> {
    (1..=ast.decls.len() as u32)
        .map(DeclId::new)
        .filter(|&d| {
            let n = ast.decls.get(d);
            n.kind() == DeclKind::Namespace
                && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

fn member_summary(ast: &Ast, ctx: DeclId) -> Vec<(DeclKind, String)> {
    ast.decls
        .members(ctx)
        .map(|d| {
            let n = ast.decls.get(d);
            let name = n
                .name()
                .as_ident()
                .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned());
            (n.kind(), name)
        })
        .collect()
}

fn assert_all_members_have_lexical_ctx(ast: &Ast, ctx: DeclId) {
    for d in ast.decls.members(ctx) {
        assert_eq!(
            ast.decls.lexical_ctx(d),
            Some(ctx),
            "member {d:?} ({:?}) of {ctx:?} has wrong lexical_ctx",
            ast.decls.get(d).kind()
        );
    }
}

#[test]
fn class_template_explicit_spec_with_trailing_fn() {
    let ast = parse(
        "\
namespace legacy { template <class T> struct C; template <> struct C<char>; }
namespace legacy { template <> struct C<char> { static int f() { return 1; } }; inline int g() { return 2; } }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    let (n1, n2) = (ns[0], ns[1]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![(DeclKind::ClassTemplate, "C".into()), (DeclKind::CXXRecord, "C".into())]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![(DeclKind::CXXRecord, "C".into()), (DeclKind::Function, "g".into())]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);

    let m1: Vec<DeclId> = ast.decls.members(n1).collect();
    let m2: Vec<DeclId> = ast.decls.members(n2).collect();
    let c_decl = m1[1];
    let c_def = m2[0];
    assert_ne!(c_decl, c_def);
    assert_eq!(ast.first(c_def), c_decl);
    assert_eq!(ast.prev(c_def), Some(c_decl));
    assert_eq!(ast.definition(c_decl), Some(c_def));
    assert_eq!(ast.definition(c_def), Some(c_def));
    assert!(ast.decl_extent(c_decl).is_some());
    assert!(ast.decl_extent(c_def).is_some());
}

#[test]
fn class_template_explicit_spec_no_trailing_fn() {
    let ast = parse(
        "\
namespace legacy { template <class T> struct C; template <> struct C<char>; }
namespace legacy { template <> struct C<char> { static int f() { return 1; } }; }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    let (n1, n2) = (ns[0], ns[1]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![(DeclKind::ClassTemplate, "C".into()), (DeclKind::CXXRecord, "C".into())]
    );
    assert_eq!(member_summary(&ast, n2), vec![(DeclKind::CXXRecord, "C".into())]);
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);
}

#[test]
fn class_template_explicit_spec_field_only_and_variants() {
    let ast = parse(
        "\
namespace legacy {
  template <class T> struct A;
  template <> struct A<char>;
  template <class T> struct B;
  B<char> *pb;
  template <class T> struct D;
  template <> struct D<char> { static int f() { return 1; } };
}
namespace legacy {
  template <> struct A<char> { int x; };
  inline int g1() { return 1; }
  template <> struct B<char> { static int fb() { return 2; } };
  inline int g2() { return 2; }
  template <> struct D<char>;
  inline int g3() { return 3; }
}
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    let (n1, n2) = (ns[0], ns[1]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![
            (DeclKind::ClassTemplate, "A".into()),
            (DeclKind::CXXRecord, "A".into()),
            (DeclKind::ClassTemplate, "B".into()),
            (DeclKind::Var, "pb".into()),
            (DeclKind::ClassTemplate, "D".into()),
            (DeclKind::CXXRecord, "D".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![
            (DeclKind::CXXRecord, "A".into()),
            (DeclKind::Function, "g1".into()),
            (DeclKind::CXXRecord, "B".into()),
            (DeclKind::Function, "g2".into()),
            (DeclKind::CXXRecord, "D".into()),
            (DeclKind::Function, "g3".into()),
        ]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);

    let m1: Vec<DeclId> = ast.decls.members(n1).collect();
    let m2: Vec<DeclId> = ast.decls.members(n2).collect();
    assert_eq!(ast.definition(m1[5]), Some(m1[5]));
    assert_eq!(ast.definition(m2[4]), Some(m1[5]));
    assert_eq!(ast.first(m2[4]), m1[5]);
}

#[test]
fn class_template_explicit_spec_three_openings() {
    let ast = parse(
        "\
namespace legacy { template <class T> struct C; template <> struct C<char>; }
namespace legacy { template <> struct C<char>; inline int g1() { return 1; } }
namespace legacy { template <> struct C<char> { static int f() { return 2; } }; inline int g2() { return 3; } }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 3);
    let (n1, n2, n3) = (ns[0], ns[1], ns[2]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![(DeclKind::ClassTemplate, "C".into()), (DeclKind::CXXRecord, "C".into())]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![(DeclKind::CXXRecord, "C".into()), (DeclKind::Function, "g1".into())]
    );
    assert_eq!(
        member_summary(&ast, n3),
        vec![(DeclKind::CXXRecord, "C".into()), (DeclKind::Function, "g2".into())]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);
    assert_all_members_have_lexical_ctx(&ast, n3);

    let c1 = ast.decls.members(n1).nth(1).unwrap();
    let c2 = ast.decls.members(n2).next().unwrap();
    let c3 = ast.decls.members(n3).next().unwrap();
    assert_eq!(ast.prev(c2), Some(c1));
    assert_eq!(ast.prev(c3), Some(c2));
    assert_eq!(ast.first(c3), c1);
    assert_eq!(ast.definition(c1), Some(c3));
}

#[test]
fn class_template_partial_spec() {
    let ast = parse(
        "\
namespace legacy { template <class T> struct P; template <class T> struct P<T*>; }
namespace legacy { template <class T> struct P<T*> { static int f() { return 1; } }; inline int g() { return 2; } }
namespace legacy { template <class T> struct Q; template <class T> struct Q<T*>; }
namespace legacy { template <class T> struct Q<T*> { static int f() { return 1; } }; }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 4);

    assert_eq!(
        member_summary(&ast, ns[0]),
        vec![(DeclKind::ClassTemplate, "P".into()), (DeclKind::CXXRecord, "P".into())]
    );
    assert_eq!(
        member_summary(&ast, ns[1]),
        vec![(DeclKind::CXXRecord, "P".into()), (DeclKind::Function, "g".into())]
    );
    assert_eq!(
        member_summary(&ast, ns[2]),
        vec![(DeclKind::ClassTemplate, "Q".into()), (DeclKind::CXXRecord, "Q".into())]
    );
    assert_eq!(member_summary(&ast, ns[3]), vec![(DeclKind::CXXRecord, "Q".into())]);
    for n in ns {
        assert_all_members_have_lexical_ctx(&ast, n);
    }
}

#[test]
fn member_class_and_enum_of_class_template() {
    let ast = parse(
        "\
namespace legacy {
  template <class T> struct Outer { struct Inner; enum class ME : int; };
  template <> struct Outer<int>::Inner;
  template <> enum class Outer<int>::ME : int;
}
namespace legacy {
  template <class T> struct Outer<T>::Inner { static int fp() { return 1; } };
  inline int g1() { return 1; }
  template <> struct Outer<int>::Inner;
  inline int g2() { return 2; }
  template <> enum class Outer<int>::ME : int { X = 1 };
  inline int g3() { return 3; }
}
namespace legacy {
  template <> struct Outer<int>::Inner { static int fi() { return 2; } };
  inline int g4() { return 4; }
}
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 3);
    let (n1, n2, n3) = (ns[0], ns[1], ns[2]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![
            (DeclKind::ClassTemplate, "Outer".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Enum, "ME".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Function, "g1".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Function, "g2".into()),
            (DeclKind::Enum, "ME".into()),
            (DeclKind::Function, "g3".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, n3),
        vec![(DeclKind::CXXRecord, "Inner".into()), (DeclKind::Function, "g4".into())]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);
    assert_all_members_have_lexical_ctx(&ast, n3);
}

#[test]
fn opaque_enums() {
    let ast = parse(
        "\
namespace legacy { enum class E : int; enum E2 : int; }
namespace legacy { enum class E : int { A = 1 }; enum E2 : int { B = 2 }; inline int g() { return 2; } }
namespace legacy { enum class E3 : int; }
namespace legacy { enum class E3 : int { C = 3 }; }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 4);

    assert_eq!(
        member_summary(&ast, ns[0]),
        vec![(DeclKind::Enum, "E".into()), (DeclKind::Enum, "E2".into())]
    );
    assert_eq!(
        member_summary(&ast, ns[1]),
        vec![
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::Function, "g".into()),
        ]
    );
    assert_eq!(member_summary(&ast, ns[2]), vec![(DeclKind::Enum, "E3".into())]);
    assert_eq!(member_summary(&ast, ns[3]), vec![(DeclKind::Enum, "E3".into())]);
    for n in ns {
        assert_all_members_have_lexical_ctx(&ast, n);
    }
}

#[test]
fn qualified_opaque_using_enum_does_not_redeclare_the_target() {
    let src = "
        namespace Source { enum class E : int; }
        namespace View { using Source::E; }
        enum class View::E : int;
        enum class Source::E : int { good };
    ";
    for compat in [19, 22] {
        let ast = parse_with_errors(src, compat, 1);
        let source = find_namespaces(&ast, "Source")[0];
        let first = ast
            .decls
            .members(source)
            .find(|&d| ast.decls.get(d).kind() == DeclKind::Enum)
            .expect("original enum declaration");
        assert_eq!(ast.redecls_of(first).count(), 2, "compat {compat}");
        assert!(ast.definition(first).is_some(), "compat {compat}");
    }
}

#[test]
fn opaque_enum_redeclared_in_second_opening() {
    let ast = parse(
        "\
namespace legacy { enum class E : int; enum E2 : int; }
namespace legacy { enum class E : int; enum E2 : int; inline int g1() { return 1; } }
namespace legacy { enum class E : int { A = 1 }; enum E2 : int { B = 2 }; inline int g2() { return 2; } }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 3);
    let (n1, n2, n3) = (ns[0], ns[1], ns[2]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![(DeclKind::Enum, "E".into()), (DeclKind::Enum, "E2".into())]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::Function, "g1".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, n3),
        vec![
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::Function, "g2".into()),
        ]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);
    assert_all_members_have_lexical_ctx(&ast, n3);

    let e1 = ast.decls.members(n1).next().unwrap();
    let e2 = ast.decls.members(n2).next().unwrap();
    let e3 = ast.decls.members(n3).next().unwrap();
    assert_eq!(ast.prev(e2), Some(e1));
    assert_eq!(ast.prev(e3), Some(e2));
    assert_eq!(ast.first(e3), e1);
    assert_eq!(ast.definition(e1), Some(e3));
}

#[test]
fn function_template_explicit_spec() {
    let ast = parse(
        "\
namespace legacy { template <class T> int fn(); template <> int fn<int>(); }
namespace legacy { template <> int fn<int>() { return 1; } inline int g() { return 2; } }
namespace legacy { template <class T> int fn2(); template <> int fn2<int>(); }
namespace legacy { template <> int fn2<int>() { return 1; } }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 4);

    assert_eq!(
        member_summary(&ast, ns[0]),
        vec![(DeclKind::FunctionTemplate, "fn".into()), (DeclKind::Function, "fn".into())]
    );
    assert_eq!(
        member_summary(&ast, ns[1]),
        vec![(DeclKind::Function, "fn".into()), (DeclKind::Function, "g".into())]
    );
    assert_eq!(
        member_summary(&ast, ns[2]),
        vec![(DeclKind::FunctionTemplate, "fn2".into()), (DeclKind::Function, "fn2".into())]
    );
    assert_eq!(member_summary(&ast, ns[3]), vec![(DeclKind::Function, "fn2".into())]);
    for n in ns {
        assert_all_members_have_lexical_ctx(&ast, n);
    }
}

#[test]
fn variable_template_explicit_and_partial_spec() {
    let ast = parse(
        "\
namespace legacy {
  template <class T> int var;
  template <> extern int var<int>;
  template <class T> extern const int cv;
  template <> extern const int cv<int>;
  template <class T> extern int pv;
  template <class T> extern int pv<T*>;
}
namespace legacy {
  template <> int var<int> = 1;
  inline int g() { return 2; }
  template <> const int cv<int> = 42;
  static_assert(cv<int> == 42);
  template <class T> int pv<T*> = 7;
}
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    let (n1, n2) = (ns[0], ns[1]);

    assert_eq!(
        member_summary(&ast, n1),
        vec![
            (DeclKind::VarTemplate, "var".into()),
            (DeclKind::Var, "var".into()),
            (DeclKind::VarTemplate, "cv".into()),
            (DeclKind::Var, "cv".into()),
            (DeclKind::VarTemplate, "pv".into()),
            (DeclKind::Var, "pv".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, n2),
        vec![
            (DeclKind::Var, "var".into()),
            (DeclKind::Function, "g".into()),
            (DeclKind::Var, "cv".into()),
            (DeclKind::StaticAssert, String::new()),
            (DeclKind::Var, "pv".into()),
        ]
    );
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);

    let v1 = ast.decls.members(n1).nth(1).unwrap();
    let v2 = ast.decls.members(n2).next().unwrap();
    assert_ne!(v1, v2);
    assert_eq!(ast.first(v2), v1);
    assert_eq!(ast.prev(v2), Some(v1));
    assert!(!ast.is_var_definition(v1));
    assert!(ast.is_var_definition(v2));
}

#[test]
fn plain_class_control() {
    let ast = parse(
        "\
namespace legacy { struct S; }
namespace legacy { struct S { static int f() { return 1; } }; inline int g() { return 2; } }
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    assert_eq!(member_summary(&ast, ns[0]), vec![(DeclKind::CXXRecord, "S".into())]);
    assert_eq!(
        member_summary(&ast, ns[1]),
        vec![(DeclKind::CXXRecord, "S".into()), (DeclKind::Function, "g".into())]
    );
    assert_all_members_have_lexical_ctx(&ast, ns[0]);
    assert_all_members_have_lexical_ctx(&ast, ns[1]);
}

#[test]
fn nested_namespace_openings() {
    let ast = parse(
        "\
namespace a::b {
  struct S;
  template <class T> struct C;
  template <> struct C<char>;
  template <class T> struct P;
  template <class T> struct P<T*>;
  template <class T> struct Outer { struct Inner; };
  template <> struct Outer<int>::Inner;
  enum class E : int;
  enum E2 : int;
  template <class T> int fn();
  template <> int fn<int>();
  template <class T> int var;
  template <> extern int var<int>;
}
namespace a::b {
  struct S { static int fs() { return 0; } };
  template <> struct C<char> { static int f() { return 1; } };
  inline int g1() { return 1; }
  template <class T> struct P<T*> { static int fp() { return 1; } };
  inline int g2() { return 2; }
  template <> struct Outer<int>::Inner { static int fi() { return 1; } };
  inline int g3() { return 3; }
  enum class E : int { A = 1 };
  enum E2 : int { B = 2 };
  inline int g4() { return 4; }
  template <> int fn<int>() { return 1; }
  template <> int var<int> = 1;
  inline int g5() { return 5; }
}
",
    );
    let bs = find_namespaces(&ast, "b");
    assert_eq!(bs.len(), 2);
    let (b1, b2) = (bs[0], bs[1]);

    assert_eq!(
        member_summary(&ast, b1),
        vec![
            (DeclKind::CXXRecord, "S".into()),
            (DeclKind::ClassTemplate, "C".into()),
            (DeclKind::CXXRecord, "C".into()),
            (DeclKind::ClassTemplate, "P".into()),
            (DeclKind::CXXRecord, "P".into()),
            (DeclKind::ClassTemplate, "Outer".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::FunctionTemplate, "fn".into()),
            (DeclKind::Function, "fn".into()),
            (DeclKind::VarTemplate, "var".into()),
            (DeclKind::Var, "var".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, b2),
        vec![
            (DeclKind::CXXRecord, "S".into()),
            (DeclKind::CXXRecord, "C".into()),
            (DeclKind::Function, "g1".into()),
            (DeclKind::CXXRecord, "P".into()),
            (DeclKind::Function, "g2".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Function, "g3".into()),
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::Function, "g4".into()),
            (DeclKind::Function, "fn".into()),
            (DeclKind::Var, "var".into()),
            (DeclKind::Function, "g5".into()),
        ]
    );
    assert_all_members_have_lexical_ctx(&ast, b1);
    assert_all_members_have_lexical_ctx(&ast, b2);
}

#[test]
fn extern_cxx_inside_namespace_openings() {
    let ast = parse(
        "\
namespace legacy {
  extern \"C++\" {
    struct S;
    template <class T> struct C;
    template <> struct C<char>;
    template <class T> struct P;
    template <class T> struct P<T*>;
    template <class T> struct Outer { struct Inner; };
    template <> struct Outer<int>::Inner;
    enum class E : int;
    enum E2 : int;
    template <class T> int fn();
    template <> int fn<int>();
    template <class T> int var;
    template <> extern int var<int>;
  }
}
namespace legacy {
  extern \"C++\" {
    struct S { static int fs() { return 0; } };
    template <> struct C<char> { static int f() { return 1; } };
    inline int g1() { return 1; }
    template <class T> struct P<T*> { static int fp() { return 1; } };
    inline int g2() { return 2; }
    template <> struct Outer<int>::Inner { static int fi() { return 1; } };
    inline int g3() { return 3; }
    enum class E : int { A = 1 };
    enum E2 : int { B = 2 };
    inline int g4() { return 4; }
    template <> int fn<int>() { return 1; }
    template <> int var<int> = 1;
    inline int g5() { return 5; }
  }
}
",
    );
    let ns = find_namespaces(&ast, "legacy");
    assert_eq!(ns.len(), 2);
    let (n1, n2) = (ns[0], ns[1]);

    let ls1: Vec<DeclId> = ast.decls.members(n1).collect();
    let ls2: Vec<DeclId> = ast.decls.members(n2).collect();
    assert_eq!(ls1.len(), 1);
    assert_eq!(ls2.len(), 1);
    assert_eq!(ast.decls.get(ls1[0]).kind(), DeclKind::LinkageSpec);
    assert_eq!(ast.decls.get(ls2[0]).kind(), DeclKind::LinkageSpec);
    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);

    let (l1, l2) = (ls1[0], ls2[0]);
    assert_eq!(
        member_summary(&ast, l1),
        vec![
            (DeclKind::CXXRecord, "S".into()),
            (DeclKind::ClassTemplate, "C".into()),
            (DeclKind::CXXRecord, "C".into()),
            (DeclKind::ClassTemplate, "P".into()),
            (DeclKind::CXXRecord, "P".into()),
            (DeclKind::ClassTemplate, "Outer".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::FunctionTemplate, "fn".into()),
            (DeclKind::Function, "fn".into()),
            (DeclKind::VarTemplate, "var".into()),
            (DeclKind::Var, "var".into()),
        ]
    );
    assert_eq!(
        member_summary(&ast, l2),
        vec![
            (DeclKind::CXXRecord, "S".into()),
            (DeclKind::CXXRecord, "C".into()),
            (DeclKind::Function, "g1".into()),
            (DeclKind::CXXRecord, "P".into()),
            (DeclKind::Function, "g2".into()),
            (DeclKind::CXXRecord, "Inner".into()),
            (DeclKind::Function, "g3".into()),
            (DeclKind::Enum, "E".into()),
            (DeclKind::Enum, "E2".into()),
            (DeclKind::Function, "g4".into()),
            (DeclKind::Function, "fn".into()),
            (DeclKind::Var, "var".into()),
            (DeclKind::Function, "g5".into()),
        ]
    );
    assert_all_members_have_lexical_ctx(&ast, l1);
    assert_all_members_have_lexical_ctx(&ast, l2);
}

#[test]
fn reopened_namespace_specs_round_trip_pch_and_bmi() {
    const BODY: &str = "\
export namespace legacy {
  template <class T> struct C;
  template <> struct C<char>;
  template <class T> struct P;
  template <class T> struct P<T*>;
  enum class E : int;
  template <class T> int fn();
  template <class T> extern const int var;
  template <> extern const int var<int>;
}
export namespace legacy {
  template <> struct C<char> { static constexpr int f() { return 1; } };
  inline constexpr int g() { return 2; }
  template <class T> struct P<T*> { static constexpr int fp() { return 3; } };
  enum class E : int;
  enum class E : int { A = 4 };
  template <> inline constexpr int fn<int>() { return 5; }
  template <> const int var<int> = 6;
}
";
    let check_ast = |ast: &Ast| {
        let ns = find_namespaces(ast, "legacy");
        assert_eq!(ns.len(), 2);
        let (n1, n2) = (ns[0], ns[1]);
        assert_eq!(
            member_summary(ast, n1),
            vec![
                (DeclKind::ClassTemplate, "C".into()),
                (DeclKind::CXXRecord, "C".into()),
                (DeclKind::ClassTemplate, "P".into()),
                (DeclKind::CXXRecord, "P".into()),
                (DeclKind::Enum, "E".into()),
                (DeclKind::FunctionTemplate, "fn".into()),
                (DeclKind::VarTemplate, "var".into()),
                (DeclKind::Var, "var".into()),
            ]
        );
        assert_eq!(
            member_summary(ast, n2),
            vec![
                (DeclKind::CXXRecord, "C".into()),
                (DeclKind::Function, "g".into()),
                (DeclKind::CXXRecord, "P".into()),
                (DeclKind::Enum, "E".into()),
                (DeclKind::Enum, "E".into()),
                (DeclKind::Function, "fn".into()),
                (DeclKind::Var, "var".into()),
            ]
        );
        assert_all_members_have_lexical_ctx(ast, n1);
        assert_all_members_have_lexical_ctx(ast, n2);

        let m1: Vec<DeclId> = ast.decls.members(n1).collect();
        let m2: Vec<DeclId> = ast.decls.members(n2).collect();
        // Class template explicit specialization redecl chain
        assert_eq!(ast.first(m2[0]), m1[1]);
        assert_eq!(ast.definition(m1[1]), Some(m2[0]));
        // Class template partial specialization redecl chain
        assert_eq!(ast.first(m2[2]), m1[3]);
        assert_eq!(ast.definition(m1[3]), Some(m2[2]));
        // Opaque enum redecl chain
        assert_eq!(ast.first(m2[3]), m1[4]);
        assert_eq!(ast.first(m2[4]), m1[4]);
        assert_eq!(ast.definition(m1[4]), Some(m2[4]));
        // Variable template explicit specialization redecl chain
        assert_eq!(ast.first(m2[6]), m1[7]);
        assert!(ast.is_var_definition(m2[6]));
    };

    // 1. Direct parse + PCH snapshot round-trip.
    let plain = BODY.replace("export ", "");
    let ast = parse(&plain);
    check_ast(&ast);
    let bytes = kiln_snap::to_bytes(&ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("PCH snapshot decodes");
    check_ast(&restored);

    // 2. C++20 module BMI declaration image round-trip.
    let dir = std::env::temp_dir().join(format!("kiln-wp3874-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bmi = dir.join("m.kbm");

    let iface = format!("export module m;\n{BODY}");
    let (tu, cap, _) = parse_module(&iface, true, Vec::new());
    let image = tu.image.expect("declaration image");
    assert_eq!(image.fallback, None, "WP-3874 shapes must be carried in BMI image");
    let mut cap = cap.expect("capsule");
    cap.sections
        .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).unwrap();

    let user = "\
import m;
static_assert(legacy::C<char>::f() == 1);
static_assert(legacy::g() == 2);
static_assert(legacy::P<int*>::fp() == 3);
static_assert(static_cast<int>(legacy::E::A) == 4);
static_assert(legacy::fn<int>() == 5);
static_assert(legacy::var<int> == 6);
";
    let (imported, _, imports) = parse_module(user, false, vec![("m".to_owned(), bmi)]);
    assert_eq!(imports, vec![None], "module import must use declaration image without replay");
    check_ast(&imported.ast);

    let _ = std::fs::remove_dir_all(&dir);
}
