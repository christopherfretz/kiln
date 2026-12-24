//! Per-opening namespace members and lexical context (WP-3874, spec/ast.md):
//! `Arena::members(opening)` lists exactly the declarations written in that
//! opening, in order, and `Arena::lexical_ctx(d)` of a declaration (including
//! a definition that redeclares an earlier declaration) is the opening that
//! directly contains it. The declarations an instantiation adds there (a
//! variable template specialization, a static data member definition
//! instantiated from an out-of-line definition) have no extent and are
//! flagged and linked as instantiations (WP-5090).

use std::sync::Arc;

use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

fn parse(src: &str) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { decl_extents: true, ..ParseOptions::default() };
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "unexpected parse/sema errors for:\n{src}");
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
        build: "test".to_owned(),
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

fn parse_with_opts(src: &str, clang_compat: u32) -> (SourceManager, Ast) {
    let sm = SourceManager::new();
    let file = sm.add_virtual("main.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let tu = {
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat,
            decl_extents: true,
            written_refs: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let target = Target::for_arch(Arch::X86_64);
        let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
        assert_eq!(
            engine.error_count(),
            0,
            "unexpected parse/sema errors (compat {clang_compat}):\n{src}"
        );
        tu
    };
    (sm, tu.ast)
}

fn parse_header_and_main(
    header_name: &str,
    header_src: &str,
    main_src: &str,
    clang_compat: u32,
) -> (SourceManager, Ast) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);
    let seq = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir()
        .join(format!("kiln-wp4738-hdr-{}-{clang_compat}-{seq}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(header_name), header_src).unwrap();
    let main_path = dir.join("main.cpp");
    std::fs::write(&main_path, main_src).unwrap();

    let sm = SourceManager::new();
    let file = sm.load_file(&main_path).expect("load main.cpp");
    let interner = Arc::new(Interner::new());
    let tu = {
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: kiln_lex::Std::Cxx20,
            clang_compat,
            decl_extents: true,
            written_refs: true,
            verify_written_refs: true,
            ..ParseOptions::default()
        };
        let mut ppo = kiln_pp::PpOptions::new(opts.std);
        ppo.parser_pragmas = true;
        let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, ppo);
        let mut fs = kiln_pp::RealFs::new();
        let dirs =
            vec![kiln_pp::SearchDirSpec::new(dir.display().to_string(), kiln_pp::DirGroup::Quoted)];
        let list = kiln_pp::SearchList::build(&dirs, true, &mut fs);
        pp.set_include_resolver(Box::new(kiln_pp::HeaderSearch::new(fs, list)));
        pp.enter_main_file(file);
        let target = Target::for_arch(Arch::X86_64);
        let (tu, _) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &engine,
            target,
            &opts,
            ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "unexpected errors (compat {clang_compat})");
        tu
    };
    let _ = std::fs::remove_dir_all(&dir);
    (sm, tu.ast)
}

fn spec_target_declared_on_line(
    ast: &Ast,
    sm: &SourceManager,
    file_suffix: &str,
    line: u32,
    name: &str,
) -> DeclId {
    let matches: Vec<DeclId> = ast
        .written_refs
        .iter()
        .filter(|(_, r)| r.role == kiln_ast::written_refs::RefRole::SpecTarget)
        .filter(|(_, r)| {
            sm.line_col(r.range.lo)
                .is_some_and(|lc| sm.file_name(lc.file).ends_with(file_suffix) && lc.line == line)
                && sm.span_text(r.range) == Some(name)
        })
        .map(|(id, _)| {
            ast.written_refs
                .declared(id)
                .unwrap_or_else(|| panic!("missing declared on {file_suffix}:{line} '{name}'"))
        })
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one spec-target '{name}' on {file_suffix}:{line}, got {matches:?}"
    );
    matches[0]
}

/// Primary repro (WP-4738, [temp.explicit]/2, [namespace.def], spec/ast.md §4.1):
/// an explicit instantiation definition in `main.cpp` following an `extern template`
/// in `h.h` records `main.cpp`'s `namespace cl` opening in both `lexical_ctx` and
/// `written_ns`, while `h.h`'s `extern template` keeps `h.h`'s `namespace cl` opening.
#[test]
fn explicit_inst_primary_repro_header_and_main() {
    const H_H: &str = "\
namespace legacy {
  namespace cl {
    int before() { return 0; }
    template<class T> struct Box { T value; };
    extern template class Box<int>;
    int after() { return 0; }
    int sibling() { return 0; }
  }
  int unrelated() { return 0; }
}
";
    const MAIN_CPP: &str = "\
#include \"h.h\"
namespace legacy { namespace cl { template class Box<int>; } }
int main() { return legacy::cl::Box<int>{legacy::unrelated()}.value; }
";
    for compat in [19, 22] {
        let (sm, ast) = parse_header_and_main("h.h", H_H, MAIN_CPP, compat);
        let cls = find_namespaces(&ast, "cl");
        assert_eq!(cls.len(), 2, "compat {compat}: two cl openings");
        let (cl_h, cl_main) = (cls[0], cls[1]);
        assert!(
            sm.file_name(sm.line_col(ast.decls.get(cl_h).loc()).unwrap().file).ends_with("h.h")
        );
        assert!(
            sm.file_name(sm.line_col(ast.decls.get(cl_main).loc()).unwrap().file)
                .ends_with("main.cpp")
        );

        let ext_decl = spec_target_declared_on_line(&ast, &sm, "h.h", 5, "Box");
        let def_decl = spec_target_declared_on_line(&ast, &sm, "main.cpp", 2, "Box");
        assert_ne!(ext_decl, def_decl, "compat {compat}: distinct DeclIds for extern vs def");
        assert_eq!(ast.first(def_decl), ext_decl);
        assert_eq!(ast.prev(def_decl), Some(ext_decl));
        assert_eq!(ast.definition(def_decl), Some(ext_decl));

        // `extern template` keeps `h.h`'s opening (unclobbered by `main.cpp`).
        assert_eq!(ast.decls.lexical_ctx(ext_decl), Some(cl_h), "compat {compat}");
        assert_eq!(ast.decls.written_ns(ext_decl), Some(cl_h), "compat {compat}");
        // Explicit instantiation definition owns `main.cpp`'s opening.
        assert_eq!(ast.decls.lexical_ctx(def_decl), Some(cl_main), "compat {compat}");
        assert_eq!(ast.decls.written_ns(def_decl), Some(cl_main), "compat {compat}");

        assert_all_members_have_lexical_ctx(&ast, cl_h);
        assert_all_members_have_lexical_ctx(&ast, cl_main);
        assert_eq!(member_summary(&ast, cl_main), vec![(DeclKind::CXXRecord, "Box".into())]);
        assert!(
            sm.file_name(sm.line_col(ast.decl_extent(ext_decl).unwrap().full.lo).unwrap().file)
                .ends_with("h.h")
        );
        assert!(
            sm.file_name(sm.line_col(ast.decl_extent(def_decl).unwrap().full.lo).unwrap().file)
                .ends_with("main.cpp")
        );
    }
}

/// Comprehensive audit of every explicit-instantiation form ([temp.explicit],
/// [namespace.def], WP-4738): class templates (`class` / `struct`), function
/// templates (explicit & deduced args), member functions, constructors, static
/// data members, member classes, and variable templates — covering `extern
/// template` plus definition, standalone definitions, standalone/repeated
/// `extern template`, same-file reopened namespaces, and qualified out-of-line
/// directives at TU scope.
#[test]
fn explicit_inst_all_forms_reopened_namespace() {
    const SRC: &str = "\
namespace legacy {
  namespace cl {
    template<class T> struct Box {
      T value;
      Box() : value(0) {}
      explicit Box(T v) : value(v) {}
      T get() { return value; }
      static T s;
      struct Inner { T x; };
    };
    template<class T> T Box<T>::s = 1;
    template<class T> T fn(T x) { return x; }
    template<class T> T var = 7;
    template<class T> constexpr T cvar = 42;

    extern template class Box<int>;
    extern template class Box<char>;
    extern template int fn<int>(int);
    extern template long Box<long>::get();
    extern template Box<long>::Box(long);
    extern template long Box<long>::s;
    extern template struct Box<short>::Inner;
    extern template int var<int>;
  }
}
namespace legacy {
  namespace cl {
    template class Box<int>;
    extern template class Box<char>;
    template struct Box<double>;
    template int fn<int>(int);
    template double fn<double>(double);
    template short fn(short);
    extern template float fn<float>(float);
    template long Box<long>::get();
    template Box<long>::Box(long);
    template float Box<float>::get();
    template long Box<long>::s;
    template float Box<float>::s;
    template struct Box<short>::Inner;
    template struct Box<float>::Inner;
    template int var<int>;
    template double var<double>;
    template const int cvar<int>;
  }
}
static_assert(legacy::cl::cvar<int> == 42);
template class legacy::cl::Box<unsigned>;
template unsigned legacy::cl::fn<unsigned>(unsigned);
template unsigned legacy::cl::var<unsigned>;
";
    for compat in [19, 22] {
        let (sm, ast) = parse_with_opts(SRC, compat);
        let cls = find_namespaces(&ast, "cl");
        assert_eq!(cls.len(), 2);
        let (n1, n2) = (cls[0], cls[1]);

        let check_pair = |l1: u32, l2: u32, name: &str| {
            let d1 = spec_target_declared_on_line(&ast, &sm, "main.cpp", l1, name);
            let d2 = spec_target_declared_on_line(&ast, &sm, "main.cpp", l2, name);
            assert_ne!(d1, d2, "compat {compat}: {name} L{l1} vs L{l2} must be distinct");
            assert_eq!(ast.first(d1), ast.first(d2), "compat {compat}: {name} same canonical");
            assert_eq!(ast.decls.lexical_ctx(d1), Some(n1), "compat {compat}: {name} L{l1} lex");
            assert_eq!(ast.decls.written_ns(d1), Some(n1), "compat {compat}: {name} L{l1} wns");
            assert_eq!(ast.decls.lexical_ctx(d2), Some(n2), "compat {compat}: {name} L{l2} lex");
            assert_eq!(ast.decls.written_ns(d2), Some(n2), "compat {compat}: {name} L{l2} wns");
        };
        let check_single = |line: u32, name: &str, lex: DeclId, wns: DeclId| {
            let d = spec_target_declared_on_line(&ast, &sm, "main.cpp", line, name);
            assert_eq!(ast.decls.lexical_ctx(d), Some(lex), "compat {compat}: {name} L{line} lex");
            assert_eq!(ast.decls.written_ns(d), Some(wns), "compat {compat}: {name} L{line} wns");
        };

        // extern template in N1 + definition (or repeated extern) in N2
        check_pair(16, 28, "Box"); // Box<int>: extern + def
        check_pair(17, 29, "Box"); // Box<char>: extern + repeated extern
        check_pair(18, 31, "fn"); // fn<int>: extern + def
        check_pair(19, 35, "get"); // Box<long>::get(): extern + def
        check_pair(20, 36, "Box"); // Box<long>::Box(long): extern + def
        check_pair(21, 38, "s"); // Box<long>::s: extern + def
        check_pair(22, 40, "Inner"); // Box<short>::Inner: extern + def
        check_pair(23, 42, "var"); // var<int>: extern + def

        // Standalone definitions & standalone extern template in N2
        check_single(30, "Box", n2, n2); // template struct Box<double>;
        check_single(32, "fn", n2, n2); // template double fn<double>(double);
        check_single(33, "fn", n2, n2); // template short fn(short);
        check_single(34, "fn", n2, n2); // extern template float fn<float>(float);
        check_single(37, "get", n2, n2); // template float Box<float>::get();
        check_single(39, "s", n2, n2); // template float Box<float>::s;
        check_single(41, "Inner", n2, n2); // template struct Box<float>::Inner;
        check_single(43, "var", n2, n2); // template double var<double>;
        check_single(44, "cvar", n2, n2); // template const int cvar<int>;

        // Qualified out-of-line explicit instantiations at TU scope:
        // lexical_ctx is TU, written_ns is the latest opening of `cl` (n2).
        check_single(48, "Box", ast.tu, n2);
        check_single(49, "fn", ast.tu, n2);
        check_single(50, "var", ast.tu, n2);

        assert_all_members_have_lexical_ctx(&ast, n1);
        assert_all_members_have_lexical_ctx(&ast, n2);
    }
}

/// Comprehensive audit of every explicit-specialization form ([temp.expl.spec],
/// [namespace.def], WP-4738): class, function, member function, static data
/// member, and variable templates — both forward-declared + defined across
/// reopened namespaces and out-of-line qualified at TU scope.
#[test]
fn explicit_spec_all_forms_written_ns_and_lexical_ctx() {
    const SRC: &str = "\
namespace legacy {
  namespace cl {
    template<class T> struct Box {
      T get();
      static T s;
    };
    template<class T> T fn(T x);
    template<class T> extern T var;

    template<> struct Box<int>;
    template<> int fn<int>(int);
    template<> extern int var<int>;
  }
}
namespace legacy {
  namespace cl {
    template<> struct Box<int> { int v; };
    template<> int fn<int>(int x) { return x + 1; }
    template<> int var<int> = 11;
    template<> long Box<long>::get() { return 22; }
    template<> long Box<long>::s = 33;
  }
}
template<> struct legacy::cl::Box<short> { short v; };
template<> short legacy::cl::fn<short>(short x) { return x; }
template<> short legacy::cl::var<short> = 44;
template<> double legacy::cl::Box<double>::get() { return 55.0; }
template<> double legacy::cl::Box<double>::s = 66.0;
";
    let (sm, ast) = parse_with_opts(SRC, 22);
    let cls = find_namespaces(&ast, "cl");
    assert_eq!(cls.len(), 2);
    let (n1, n2) = (cls[0], cls[1]);

    let check = |line: u32, name: &str, lex: DeclId, wns: DeclId| {
        let d = spec_target_declared_on_line(&ast, &sm, "main.cpp", line, name);
        assert_eq!(ast.decls.lexical_ctx(d), Some(lex), "{name} L{line} lexical_ctx");
        assert_eq!(ast.decls.written_ns(d), Some(wns), "{name} L{line} written_ns");
    };
    let find_redecl_on_line = |line: u32, name: &str| -> DeclId {
        (1..=ast.decls.len() as u32)
            .map(DeclId::new)
            .find(|&d| {
                let n = ast.decls.get(d);
                n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
                    && sm.line_col(n.loc()).is_some_and(|lc| lc.line == line)
            })
            .unwrap_or_else(|| panic!("missing decl '{name}' on line {line}"))
    };

    // Forward declarations in N1
    check(10, "Box", n1, n1);
    check(11, "fn", n1, n1);
    check(12, "var", n1, n1);

    // Definitions in reopened N2
    check(17, "Box", n2, n2);
    check(18, "fn", n2, n2);
    check(19, "var", n2, n2);
    let m_get_n2 = find_redecl_on_line(20, "get");
    assert_eq!(ast.decls.lexical_ctx(m_get_n2), Some(n2));
    assert_eq!(ast.decls.written_ns(m_get_n2), Some(n2));
    let m_s_n2 = find_redecl_on_line(21, "s");
    assert_eq!(ast.decls.lexical_ctx(m_s_n2), Some(n2));
    assert_eq!(ast.decls.written_ns(m_s_n2), Some(n2));

    // Out-of-line qualified specializations at TU scope
    check(24, "Box", ast.tu, n2);
    check(25, "fn", ast.tu, n2);
    check(26, "var", ast.tu, n2);
    let m_get_tu = find_redecl_on_line(27, "get");
    assert_eq!(ast.decls.lexical_ctx(m_get_tu), Some(ast.tu));
    let m_s_tu = find_redecl_on_line(28, "s");
    assert_eq!(ast.decls.lexical_ctx(m_s_tu), Some(ast.tu));

    assert_all_members_have_lexical_ctx(&ast, n1);
    assert_all_members_have_lexical_ctx(&ast, n2);
}

/// Inline namespaces ([namespace.def], [temp.explicit]/2, [temp.expl.spec]):
/// reopened inline namespace openings (header + main and same-file) as well as
/// an explicit instantiation written directly in the enclosing non-inline
/// namespace of an inline namespace.
#[test]
fn explicit_inst_and_spec_inline_namespaces() {
    const H_H: &str = "\
namespace legacy {
  inline namespace v1 {
    template<class T> struct Box {
      T value;
      T get() { return value; }
      static T s;
    };
    template<class T> T Box<T>::s = 1;
    template<class T> T fn(T x) { return x; }
    template<class T> T var = 2;

    extern template class Box<int>;
    extern template int fn<int>(int);
    extern template long Box<long>::get();
    extern template long Box<long>::s;
    extern template int var<int>;
    template<> struct Box<short>;
  }
}
";
    const MAIN_CPP: &str = "\
#include \"h_inline.h\"
namespace legacy {
  inline namespace v1 {
    template class Box<int>;
    template int fn<int>(int);
    template long Box<long>::get();
    template long Box<long>::s;
    template int var<int>;
    template<> struct Box<short> { short v; };
  }
}
namespace legacy {
  template class Box<double>;
}
";
    let (sm, ast) = parse_header_and_main("h_inline.h", H_H, MAIN_CPP, 22);
    let v1s = find_namespaces(&ast, "v1");
    assert_eq!(v1s.len(), 2);
    let (v1_h, v1_main) = (v1s[0], v1s[1]);
    let legs = find_namespaces(&ast, "legacy");
    assert_eq!(legs.len(), 3);
    let leg_outer = legs[2];

    for (h_line, m_line, name) in [
        (12, 4, "Box"),
        (13, 5, "fn"),
        (14, 6, "get"),
        (15, 7, "s"),
        (16, 8, "var"),
        (17, 9, "Box"),
    ] {
        let d_h = spec_target_declared_on_line(&ast, &sm, "h_inline.h", h_line, name);
        let d_m = spec_target_declared_on_line(&ast, &sm, "main.cpp", m_line, name);
        assert_ne!(d_h, d_m, "{name}");
        assert_eq!(ast.decls.lexical_ctx(d_h), Some(v1_h), "{name} header lex");
        assert_eq!(ast.decls.written_ns(d_h), Some(v1_h), "{name} header wns");
        assert_eq!(ast.decls.lexical_ctx(d_m), Some(v1_main), "{name} main lex");
        assert_eq!(ast.decls.written_ns(d_m), Some(v1_main), "{name} main wns");
    }

    // Explicit instantiation in enclosing `namespace legacy` of template in `inline namespace v1`.
    let d_outer = spec_target_declared_on_line(&ast, &sm, "main.cpp", 13, "Box");
    assert_eq!(ast.decls.lexical_ctx(d_outer), Some(leg_outer));
    assert_eq!(ast.decls.written_ns(d_outer), Some(leg_outer));

    assert_all_members_have_lexical_ctx(&ast, v1_h);
    assert_all_members_have_lexical_ctx(&ast, v1_main);
    assert_all_members_have_lexical_ctx(&ast, leg_outer);
}

/// Visibility of explicit instantiations in reopened namespaces stays aligned
/// with clang (`spec/codegen.md` §8): visibility walks from the template's
/// namespace opening (`ctx`), while `lexical_ctx` and `written_ns` name the
/// written opening.
#[test]
fn explicit_inst_hidden_namespace_visibility_preserved() {
    use kiln_ast::visibility::{Visibility, VisibilityOptions, visibility};

    const SRC: &str = "\
namespace cl1 {
  template<class T> struct Box { T f() { return 0; } };
}
namespace __attribute__((visibility(\"hidden\"))) cl1 {
  template class Box<int>;
}
namespace __attribute__((visibility(\"hidden\"))) cl2 {
  template<class T> struct Box2 { T f() { return 0; } };
  extern template class Box2<int>;
}
namespace cl2 {
  template class Box2<int>;
}
";
    let (sm, ast) = parse_with_opts(SRC, 22);
    let cl1s = find_namespaces(&ast, "cl1");
    let cl2s = find_namespaces(&ast, "cl2");
    let box1 = spec_target_declared_on_line(&ast, &sm, "main.cpp", 5, "Box");
    let box2_ext = spec_target_declared_on_line(&ast, &sm, "main.cpp", 9, "Box2");
    let box2_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 12, "Box2");

    assert_eq!(ast.decls.lexical_ctx(box1), Some(cl1s[1]));
    assert_eq!(ast.decls.written_ns(box1), Some(cl1s[1]));
    assert_eq!(ast.decls.lexical_ctx(box2_ext), Some(cl2s[0]));
    assert_eq!(ast.decls.written_ns(box2_ext), Some(cl2s[0]));
    assert_eq!(ast.decls.lexical_ctx(box2_def), Some(cl2s[1]));
    assert_eq!(ast.decls.written_ns(box2_def), Some(cl2s[1]));

    let opts = VisibilityOptions::default();
    assert_eq!(visibility(&ast, box1, &opts), Visibility::Default);
    assert_eq!(visibility(&ast, box2_def, &opts), Visibility::Hidden);
}

fn check_round_trip_reopened_explicit_inst_ast(ast: &Ast, tag: &str) {
    let cls = find_namespaces(ast, "cl");
    assert_eq!(cls.len(), 2, "{tag}: two cl openings");
    let (cl1, cl2) = (cls[0], cls[1]);
    assert_all_members_have_lexical_ctx(ast, cl1);
    assert_all_members_have_lexical_ctx(ast, cl2);

    let find_named = |ns: DeclId, kind: DeclKind, name: &str| -> DeclId {
        ast.decls
            .members(ns)
            .find(|&d| {
                let n = ast.decls.get(d);
                n.kind() == kind
                    && n.name().as_ident().is_some_and(|s| ast.symbols().as_str(s) == name)
            })
            .unwrap_or_else(|| panic!("{tag}: missing {kind:?} '{name}' in {ns:?}"))
    };

    let box_ext = find_named(cl1, DeclKind::CXXRecord, "Box");
    let box_def = find_named(cl2, DeclKind::CXXRecord, "Box");
    assert_ne!(box_ext, box_def, "{tag}: Box<int> extern vs def distinct");
    assert_eq!(ast.first(box_def), box_ext, "{tag}");
    assert_eq!(ast.decls.lexical_ctx(box_ext), Some(cl1), "{tag}: Box<int> extern lex");
    assert_eq!(ast.decls.written_ns(box_ext), Some(cl1), "{tag}: Box<int> extern wns");
    assert_eq!(ast.decls.lexical_ctx(box_def), Some(cl2), "{tag}: Box<int> def lex");
    assert_eq!(ast.decls.written_ns(box_def), Some(cl2), "{tag}: Box<int> def wns");

    // Explicit specializations in cl2 keep cl2 as both lexical_ctx and written_ns.
    for (kind, name) in
        [(DeclKind::CXXRecord, "Spec"), (DeclKind::Function, "fn"), (DeclKind::Var, "var")]
    {
        let d = find_named(cl2, kind, name);
        assert_eq!(ast.decls.lexical_ctx(d), Some(cl2), "{tag}: spec {name} lex");
        assert_eq!(ast.decls.written_ns(d), Some(cl2), "{tag}: spec {name} wns");
    }

    // Inline namespace v1 openings.
    let v1s = find_namespaces(ast, "v1");
    assert_eq!(v1s.len(), 2, "{tag}: two v1 openings");
    let (v1_1, v1_2) = (v1s[0], v1s[1]);
    assert_all_members_have_lexical_ctx(ast, v1_1);
    assert_all_members_have_lexical_ctx(ast, v1_2);
    let inl_ext = find_named(v1_1, DeclKind::CXXRecord, "InlBox");
    let inl_def = find_named(v1_2, DeclKind::CXXRecord, "InlBox");
    assert_ne!(inl_ext, inl_def, "{tag}: InlBox<int> extern vs def distinct");
    assert_eq!(ast.first(inl_def), inl_ext, "{tag}");
    assert_eq!(ast.decls.lexical_ctx(inl_ext), Some(v1_1), "{tag}: InlBox extern lex");
    assert_eq!(ast.decls.written_ns(inl_ext), Some(v1_1), "{tag}: InlBox extern wns");
    assert_eq!(ast.decls.lexical_ctx(inl_def), Some(v1_2), "{tag}: InlBox def lex");
    assert_eq!(ast.decls.written_ns(inl_def), Some(v1_2), "{tag}: InlBox def wns");
}

/// PCH snapshot and C++20 module BMI native image round-trips ([temp.explicit],
/// [temp.expl.spec], [namespace.def], WP-4738): `lexical_ctx`, `written_ns`,
/// and per-opening namespace membership survive both `kiln_snap` and BMI
/// declaration image export/import without fallback.
#[test]
fn explicit_inst_reopened_namespace_round_trip_pch_and_bmi() {
    const BODY: &str = "\
export namespace legacy {
  namespace cl {
    template<class T> struct Box { T value; };
    extern template class Box<int>;
    template<class T> struct Spec;
    template<> struct Spec<int>;
    template<class T> int fn(T);
    template<class T> extern const int var;
    template<> extern const int var<int>;
  }
  inline namespace v1 {
    template<class T> struct InlBox { T value; };
    extern template class InlBox<int>;
  }
}
export namespace legacy {
  namespace cl {
    template class Box<int>;
    template<> struct Spec<int> { static constexpr int get() { return 1; } };
    template<> inline constexpr int fn<int>(int x) { return x + 2; }
    template<> const int var<int> = 3;
  }
  inline namespace v1 {
    template class InlBox<int>;
  }
}
";
    // 1. Direct parse + PCH snapshot round-trip.
    let plain = BODY.replace("export ", "");
    let ast = parse(&plain);
    check_round_trip_reopened_explicit_inst_ast(&ast, "direct");
    let bytes = kiln_snap::to_bytes(&ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("PCH snapshot decodes");
    check_round_trip_reopened_explicit_inst_ast(&restored, "pch-snapshot");

    // 2. C++20 module BMI native declaration image round-trip.
    let dir = std::env::temp_dir().join(format!("kiln-wp4738-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bmi = dir.join("m.kbm");

    let iface = format!("export module m;\n{BODY}");
    let (tu, cap, _) = parse_module(&iface, true, Vec::new());
    let image = tu.image.expect("declaration image");
    assert_eq!(image.fallback, None, "WP-4738 explicit insts must be carried in BMI image");
    let mut cap = cap.expect("capsule");
    cap.sections
        .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).unwrap();

    let user = "\
import m;
static_assert(legacy::cl::Spec<int>::get() == 1);
static_assert(legacy::cl::fn<int>(1) == 3);
static_assert(legacy::cl::var<int> == 3);
int use() { return legacy::cl::Box<int>{4}.value + legacy::InlBox<int>{5}.value; }
";
    let (imported, _, imports) = parse_module(user, false, vec![("m".to_owned(), bmi)]);
    assert_eq!(imports, vec![None], "module import must use declaration image without replay");
    check_round_trip_reopened_explicit_inst_ast(&imported.ast, "bmi-image");

    let _ = std::fs::remove_dir_all(&dir);
}

/// WP-4738 r2 (F1, F2, F3, F4):
/// - F1: no-effect explicit instantiations after an explicit specialization
///   (class and member class) create redeclarations in their own opening.
/// - F2: member class explicit specialization forward-declared and defined in a
///   reopened namespace records the enclosing opening in `written_ns` (and
///   survives PCH + BMI carry).
/// - F3: variable and static data member explicit instantiation definitions do
///   not carry `VarStorage::Extern` and are not `is_var_definition`, and
///   kiln-only non-class directive redecls are hidden from `-fdump-ast`.
/// - F4: `members(opening)` includes `extern template` declarations for
///   functions and member functions (first and repeated).
#[test]
#[allow(clippy::too_many_lines)]
fn wp4738_r2_no_effect_member_class_spec_storage_and_members() {
    use kiln_ast::decl::VarStorage;

    // F1 + F2 + F3 + F4 in one clean unit (zero errors; tested at compat 19 & 22).
    const SRC: &str = "\
namespace n {
  template<class T> struct B {
    struct In {};
    int get() { return 1; }
    static long s;
  };
  template<class T> long B<T>::s = 7;
  template<class T> T fn(T x) { return x; }
  template<class T> T v = 1;

  template<> struct B<int> {};
  template<> struct B<char>::In;
  template<> struct B<double>::In {};

  extern template int fn<int>(int);
  extern template int B<long>::get();
  extern template int v<int>;
  extern template long B<long>::s;
  extern template struct B<short>::In;
}
namespace n {
  template<> struct B<char>::In { int z; };

  extern template struct B<int>;
  extern template struct B<double>::In;
  extern template int fn<int>(int);
  extern template int B<long>::get();

  template int fn<int>(int);
  template int B<long>::get();
  template int v<int>;
  template long B<long>::s;
  template struct B<short>::In;
}
";
    for compat in [19, 22] {
        let (sm, ast) = parse_with_opts(SRC, compat);
        let ns = find_namespaces(&ast, "n");
        assert_eq!(ns.len(), 2);
        let (n1, n2) = (ns[0], ns[1]);
        let m1: Vec<DeclId> = ast.members(n1).collect();
        let m2: Vec<DeclId> = ast.members(n2).collect();

        // F1: no-effect `extern template struct B<int>;` (line 24) and
        // `extern template struct B<double>::In;` (line 25) own opening 2.
        let no_eff_cls = spec_target_declared_on_line(&ast, &sm, "main.cpp", 24, "B");
        assert_eq!(ast.decls.lexical_ctx(no_eff_cls), Some(n2));
        assert_eq!(ast.decls.written_ns(no_eff_cls), Some(n2));
        assert!(m2.contains(&no_eff_cls), "compat {compat}: no-effect class in members(n2)");

        let no_eff_mem = spec_target_declared_on_line(&ast, &sm, "main.cpp", 25, "In");
        assert_eq!(ast.decls.lexical_ctx(no_eff_mem), Some(n2));
        assert_eq!(ast.decls.written_ns(no_eff_mem), Some(n2));
        assert!(m2.contains(&no_eff_mem), "compat {compat}: no-effect member class in members(n2)");
        assert!(ast.decls.get(no_eff_mem).misc().expl_inst_directive());

        // F2: member class explicit specialization `B<char>::In` forward-declared in n1
        // (line 12) and defined in n2 (line 22) has `written_ns == n1` / `n2`.
        let record_on_line = |members: &[DeclId], line: u32, want: &str| -> DeclId {
            members
                .iter()
                .copied()
                .find(|&d| {
                    ast.decls.get(d).kind() == DeclKind::CXXRecord
                        && ast
                            .decls
                            .get(d)
                            .name()
                            .as_ident()
                            .is_some_and(|s| ast.symbols().as_str(s) == want)
                        && sm.line_col(ast.decls.get(d).loc()).is_some_and(|lc| lc.line == line)
                })
                .unwrap_or_else(|| panic!("compat {compat}: missing record {want} at line {line}"))
        };
        let mem_spec_1 = record_on_line(&m1, 12, "In");
        let mem_spec_2 = record_on_line(&m2, 22, "In");
        assert_ne!(mem_spec_1, mem_spec_2);
        assert_eq!(ast.decls.lexical_ctx(mem_spec_1), Some(n1));
        assert_eq!(ast.decls.written_ns(mem_spec_1), Some(n1));
        assert_eq!(ast.decls.lexical_ctx(mem_spec_2), Some(n2));
        assert_eq!(ast.decls.written_ns(mem_spec_2), Some(n2));

        // F4: `extern template` for fn and member fn (first in n1, repeated in n2)
        // are listed in `members(opening)`.
        let fn_ext_1 = spec_target_declared_on_line(&ast, &sm, "main.cpp", 15, "fn");
        let mfn_ext_1 = spec_target_declared_on_line(&ast, &sm, "main.cpp", 16, "get");
        let fn_ext_2 = spec_target_declared_on_line(&ast, &sm, "main.cpp", 26, "fn");
        let mfn_ext_2 = spec_target_declared_on_line(&ast, &sm, "main.cpp", 27, "get");
        assert!(m1.contains(&fn_ext_1), "compat {compat}: first extern fn in members(n1)");
        assert!(m1.contains(&mfn_ext_1), "compat {compat}: first extern member fn in members(n1)");
        assert!(m2.contains(&fn_ext_2), "compat {compat}: repeated extern fn in members(n2)");
        assert!(
            m2.contains(&mfn_ext_2),
            "compat {compat}: repeated extern member fn in members(n2)"
        );

        // F3: var and static-member explicit instantiation DEFINITIONS do not have
        // `VarStorage::Extern` and are not `is_var_definition`, whereas `extern template`
        // keeps `VarStorage::Extern`.
        let v_ext = spec_target_declared_on_line(&ast, &sm, "main.cpp", 17, "v");
        let s_ext = spec_target_declared_on_line(&ast, &sm, "main.cpp", 18, "s");
        let v_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 31, "v");
        let s_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 32, "s");
        assert_eq!(ast.decls.var(v_ext).unwrap().spec.storage(), VarStorage::Extern);
        assert_eq!(ast.decls.var(s_ext).unwrap().spec.storage(), VarStorage::Extern);
        assert_eq!(ast.decls.var(v_def).unwrap().spec.storage(), VarStorage::None);
        assert_eq!(ast.decls.var(s_def).unwrap().spec.storage(), VarStorage::None);
        assert!(!ast.is_var_definition(v_def));
        assert!(!ast.is_var_definition(s_def));

        // F3: AST dump hides all kiln-only non-class explicit instantiation directive
        // redecls (opening 2 dumps only the member class spec `B<char>::In` and the
        // clang-matching `ClassTemplateSpecializationDecl explicit_instantiation_declaration`).
        let mut buf = Vec::new();
        kiln_ast::dump::dump(&ast, &kiln_ast::dump::DumpOptions::default(), &mut buf).unwrap();
        let dump = String::from_utf8(buf).unwrap();
        let n2_pos = dump.find("NamespaceDecl n original Namespace 'n'").expect("n2 in dump");
        let n2_dump = &dump[n2_pos..];
        assert!(
            n2_dump.contains(
                "ClassTemplateSpecializationDecl parent struct B explicit_instantiation_declaration"
            ),
            "compat {compat}: opening 2 must dump no-effect class inst matching clang:\n{n2_dump}"
        );
        assert!(
            !n2_dump.contains("VarTemplateSpecializationDecl")
                && !n2_dump.contains("VarDecl")
                && !n2_dump.contains("FunctionDecl")
                && !n2_dump.contains("CXXMethodDecl"),
            "compat {compat}: opening 2 must hide kiln-only fn/var/member directive redecls:\n{n2_dump}"
        );

        assert_all_members_have_lexical_ctx(&ast, n1);
        assert_all_members_have_lexical_ctx(&ast, n2);
    }
}

/// WP-4738 r2 (F1 warning case): `template struct B<int>;` and
/// `template struct B<double>::In;` after explicit specialization create
/// redeclarations in opening 2 with `explicit_instantiation_definition` dump
/// kind for the class form.
#[test]
fn wp4738_r2_no_effect_class_and_member_def_warning_case() {
    const WARN_SRC: &str = "\
namespace n {
  template<class T> struct B { struct In {}; };
  template<> struct B<int> {};
  template<> struct B<double>::In {};
}
namespace n {
  template struct B<int>;
  template struct B<double>::In;
}
";
    let (sm, ast) = parse_with_opts(WARN_SRC, 19);
    let ns = find_namespaces(&ast, "n");
    let n2 = ns[1];
    let cls_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 7, "B");
    let mem_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 8, "In");
    assert_eq!(ast.decls.lexical_ctx(cls_def), Some(n2));
    assert_eq!(ast.decls.written_ns(cls_def), Some(n2));
    assert_eq!(ast.decls.lexical_ctx(mem_def), Some(n2));
    assert_eq!(ast.decls.written_ns(mem_def), Some(n2));
    let mut buf = Vec::new();
    kiln_ast::dump::dump(&ast, &kiln_ast::dump::DumpOptions::default(), &mut buf).unwrap();
    let dump = String::from_utf8(buf).unwrap();
    assert!(
        dump.contains(
            "ClassTemplateSpecializationDecl parent struct B explicit_instantiation_definition"
        ),
        "expected explicit_instantiation_definition on no-effect class def:\n{dump}"
    );
}

/// WP-4738 r2 (F2 PCH & BMI carry): member class explicit specialization in a
/// reopened namespace keeps `written_ns == n2` across PCH snapshot and C++20
/// module BMI import.
#[test]
fn wp4738_r2_member_class_explicit_spec_pch_and_bmi() {
    const F2_BODY: &str = "\
export namespace legacy {
  namespace cl {
    template<class T> struct Box { struct In; };
    template<> struct Box<char>::In;
  }
}
export namespace legacy {
  namespace cl {
    template<> struct Box<char>::In { int z; };
  }
}
";
    let check_f2 = |ast: &Ast, tag: &str| {
        let cls = find_namespaces(ast, "cl");
        assert_eq!(cls.len(), 2, "{tag}: two openings of cl");
        let (n1, n2) = (cls[0], cls[1]);
        let is_in = |d: DeclId| {
            ast.decls.get(d).kind() == DeclKind::CXXRecord
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == "In")
        };
        let in1 = ast
            .members(n1)
            .find(|&d| is_in(d))
            .unwrap_or_else(|| panic!("{tag}: Box<char>::In fwd in n1"));
        let in2 = ast
            .members(n2)
            .find(|&d| is_in(d))
            .unwrap_or_else(|| panic!("{tag}: Box<char>::In def in n2"));
        assert_eq!(ast.decls.lexical_ctx(in1), Some(n1), "{tag}: in1 lex");
        assert_eq!(ast.decls.written_ns(in1), Some(n1), "{tag}: in1 wns");
        assert_eq!(ast.decls.lexical_ctx(in2), Some(n2), "{tag}: in2 lex");
        assert_eq!(ast.decls.written_ns(in2), Some(n2), "{tag}: in2 wns");
    };
    let plain = F2_BODY.replace("export ", "");
    let ast = parse(&plain);
    check_f2(&ast, "direct");
    let bytes = kiln_snap::to_bytes(&ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("PCH snapshot");
    check_f2(&restored, "pch");

    let dir = std::env::temp_dir().join(format!("kiln-wp4738-f2-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bmi = dir.join("m.kbm");
    let iface = format!("export module m;\n{F2_BODY}");
    let (tu, cap, _) = parse_module(&iface, true, Vec::new());
    let mut cap = cap.expect("capsule");
    if let Some(image) = tu.image
        && image.fallback.is_none()
    {
        cap.sections
            .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    }
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).unwrap();
    let (imported, _, _) = parse_module(
        "import m;\nint f(legacy::cl::Box<char>::In x) { return x.z; }\n",
        false,
        vec![("m".to_owned(), bmi)],
    );
    check_f2(&imported.ast, "bmi");
    let _ = std::fs::remove_dir_all(&dir);
}

/// WP-4738 r3 (F10; [temp.explicit]/8, [temp.expl.spec], [namespace.def]):
/// no-effect explicit instantiation declarations (`extern template` in opening 2)
/// and definitions (`template` in opening 3) following explicit specializations
/// (opening 1) for function templates, member functions, and variable templates
/// record their own enclosing opening in `lexical_ctx`, `written_ns`,
/// `members(opening)`, and `written_refs` owner, while staying hidden from
/// `-fdump-ast`.
#[test]
fn wp4738_r3_no_effect_fn_member_fn_and_var_after_explicit_spec() {
    use kiln_ast::decl::VarStorage;

    const SRC: &str = "\
namespace n {
  template<class T> struct B { void m() {} };
  template<class T> int f(T x) { return x; }
  template<class T> int v = 1;

  template<> void B<char>::m() {}
  template<> int f<int>(int x) { return x + 1; }
  template<> int v<int> = 2;
}
namespace n {
  extern template void B<char>::m();
  extern template int f<int>(int);
  extern template int v<int>;
}
namespace n {
  template void B<char>::m();
  template int f<int>(int);
  template int v<int>;
}
";
    for compat in [19, 22] {
        let (sm, ast) = parse_with_opts(SRC, compat);
        let ns = find_namespaces(&ast, "n");
        assert_eq!(ns.len(), 3, "compat {compat}: three openings of n");
        let (n1, n2, n3) = (ns[0], ns[1], ns[2]);
        let m2: Vec<DeclId> = ast.members(n2).collect();
        let m3: Vec<DeclId> = ast.members(n3).collect();

        for (line, name, opening, members, label) in [
            (11, "m", n2, &m2, "extern member fn after explicit spec"),
            (12, "f", n2, &m2, "extern fn template after explicit spec"),
            (13, "v", n2, &m2, "extern var template after explicit spec"),
            (16, "m", n3, &m3, "def member fn after explicit spec"),
            (17, "f", n3, &m3, "def fn template after explicit spec"),
            (18, "v", n3, &m3, "def var template after explicit spec"),
        ] {
            let d = spec_target_declared_on_line(&ast, &sm, "main.cpp", line, name);
            assert_eq!(ast.decls.lexical_ctx(d), Some(opening), "compat {compat}: {label} lex");
            assert_eq!(ast.decls.written_ns(d), Some(opening), "compat {compat}: {label} wns");
            assert!(members.contains(&d), "compat {compat}: {label} in members(opening)");
            assert!(
                ast.decls.get(d).misc().expl_inst_directive(),
                "compat {compat}: {label} carries expl_inst_directive"
            );
        }

        let v_ext = spec_target_declared_on_line(&ast, &sm, "main.cpp", 13, "v");
        let v_def = spec_target_declared_on_line(&ast, &sm, "main.cpp", 18, "v");
        assert_eq!(ast.decls.var(v_ext).unwrap().spec.storage(), VarStorage::Extern);
        assert_eq!(ast.decls.var(v_def).unwrap().spec.storage(), VarStorage::None);
        assert!(!ast.is_var_definition(v_def));

        let mut buf = Vec::new();
        kiln_ast::dump::dump(&ast, &kiln_ast::dump::DumpOptions::default(), &mut buf).unwrap();
        let dump = String::from_utf8(buf).unwrap();
        let n2_pos = dump.find("NamespaceDecl n original Namespace 'n'").expect("n2 in dump");
        let tail = &dump[n2_pos..];
        assert!(
            !tail.contains("FunctionDecl")
                && !tail.contains("CXXMethodDecl")
                && !tail.contains("VarTemplateSpecializationDecl"),
            "compat {compat}: openings 2 and 3 must hide no-effect fn/member-fn/var redecls:\n{tail}"
        );

        assert_all_members_have_lexical_ctx(&ast, n1);
        assert_all_members_have_lexical_ctx(&ast, n2);
        assert_all_members_have_lexical_ctx(&ast, n3);
    }
}

// ---------------------------------------------------------------------------
// WP-5090: instantiated members reached through an out-of-line definition
// ([temp.inst]/4, [class.static.data]/3, [temp.explicit], [temp.expl.spec]).
// ---------------------------------------------------------------------------

/// The class template, its out-of-line member definitions (one per member
/// kind, plus member templates and a member class template) and a variable
/// template, all in one opening of `n`.
const WP5090_PRELUDE: &str = "\
namespace n {
template<class T> struct R {
  static int h;
  void f();
  struct In;
  enum class E : int;
  template<class U> struct M { static int k; };
  template<class U> void g(U);
  template<class U> static int vm;
  struct In2 { static int c; };
  template<class U> struct Q;
};
template<class T> int R<T>::h = 0;
template<class T> void R<T>::f() {}
template<class T> struct R<T>::In { int x; };
template<class T> enum class R<T>::E : int { a };
template<class T> template<class U> int R<T>::M<U>::k = 1;
template<class T> template<class U> void R<T>::g(U) {}
template<class T> template<class U> int R<T>::vm = 2;
template<class T> int R<T>::In2::c = 3;
template<class T> template<class U> struct R<T>::Q { static int z; };
template<class T> template<class U> int R<T>::Q<U>::z = 4;
template<class T> int vt = 5;
}
";

fn decl_name(ast: &Ast, d: DeclId) -> String {
    ast.decls
        .get(d)
        .name()
        .as_ident()
        .map_or_else(String::new, |s| ast.symbols().as_str(s).to_owned())
}

/// Every member of `ctx` without a declaration-extent row (so not written)
/// is either `IMPLICIT` or an instantiation: it has a template link
/// (`templ_link`), names its pattern (`instantiated_from`), and reports an
/// instantiation kind, never `ExplicitSpecialization` (spec/ast.md §4.3).
fn assert_unwritten_members_are_linked(ast: &Ast, ctx: DeclId, tag: &str) {
    use kiln_ast::decl::DeclFlags;
    use kiln_ast::templates::SpecKind;
    for d in ast.members(ctx) {
        if ast.decl_extent(d).is_some() || ast.decls.get(d).has(DeclFlags::IMPLICIT) {
            continue;
        }
        let what = format!("{tag}: unwritten member {d:?} {} of {ctx:?}", decl_name(ast, d));
        assert!(!ast.templ_link(d).is_none(), "{what} has no template link");
        assert!(ast.instantiated_from(d).is_some(), "{what} has no pattern");
        let kind = ast
            .spec_info(d)
            .map(|(_, s)| s.kind)
            .or_else(|| ast.member_spec_info(d).map(|(_, s)| s.kind));
        assert!(
            matches!(
                kind,
                Some(
                    SpecKind::ImplicitInstantiation
                        | SpecKind::ExplicitInstantiationDeclaration
                        | SpecKind::ExplicitInstantiationDefinition
                )
            ),
            "{what} reports kind {kind:?}"
        );
    }
}

/// The members of `ctx` without a declaration-extent row, by name.
fn unwritten_members(ast: &Ast, ctx: DeclId) -> Vec<(DeclId, String)> {
    use kiln_ast::decl::DeclFlags;
    ast.members(ctx)
        .filter(|&d| ast.decl_extent(d).is_none() && !ast.decls.get(d).has(DeclFlags::IMPLICIT))
        .map(|d| (d, decl_name(ast, d)))
        .collect()
}

/// Checks the instantiated definition of static data member `name` listed
/// in opening `n`: not written, linked to the member's in-class pattern
/// with the member's own record and instantiation kind `kind`, and
/// instantiated from the out-of-line definition written in `n`.
fn check_instantiated_member_def(
    ast: &Ast,
    n: DeclId,
    name: &str,
    kind: kiln_ast::templates::SpecKind,
    tag: &str,
) {
    let found: Vec<DeclId> =
        unwritten_members(ast, n).into_iter().filter(|(_, s)| s == name).map(|(d, _)| d).collect();
    assert_eq!(found.len(), 1, "{tag}: one instantiated `{name}` in members(n)");
    check_instantiated_member(ast, n, found[0], kind, tag);
}

/// [`check_instantiated_member_def`] for member `d` of opening `n`.
fn check_instantiated_member(
    ast: &Ast,
    n: DeclId,
    d: DeclId,
    kind: kiln_ast::templates::SpecKind,
    tag: &str,
) {
    use kiln_ast::decl::DeclFlags;
    assert!(ast.members(n).any(|m| m == d), "{tag}: listed in members(n)");
    assert!(ast.decl_extent(d).is_none(), "{tag}: not written");
    assert_eq!(ast.decls.get(d).kind(), DeclKind::Var, "{tag}");
    assert_eq!(ast.decls.lexical_ctx(d), Some(n), "{tag}: lexical_ctx");
    // Not flagged IMPLICIT: a variable template specialization is not
    // either; the instantiation kind says it is not written.
    assert!(!ast.decls.get(d).has(DeclFlags::IMPLICIT), "{tag}");
    let first = ast.first(d);
    assert_ne!(first, d, "{tag}: a redeclaration of the member");
    assert_eq!(ast.templ_link(d), ast.templ_link(first), "{tag}: the member's template link");
    let (_, info) = ast.member_spec_info(d).unwrap_or_else(|| panic!("{tag}: member record"));
    assert_eq!(info.kind, kind, "{tag}: instantiation kind");
    // The member's record names the pattern member (the in-class
    // declaration of the template's member).
    let pattern = info.instantiated_from;
    assert_eq!(Some(pattern), ast.instantiated_from(first), "{tag}: pattern member");
    assert!(ast.is_in_class_static(pattern), "{tag}: pattern is the in-class member");
    // `instantiated_from` is the out-of-line definition it was instantiated
    // from, written in `n`.
    let def = ast.instantiated_from(d).expect("out-of-line definition");
    assert_eq!(ast.templates.instantiated_from_map(d), Some(def), "{tag}");
    assert_ne!(def, pattern, "{tag}");
    assert_eq!(ast.first(def), pattern, "{tag}: the pattern's out-of-line definition");
    assert!(ast.decl_extent(def).is_some(), "{tag}: the definition is written");
    assert_eq!(ast.decls.lexical_ctx(def), Some(n), "{tag}: written in n");
    assert!(ast.is_var_definition(d), "{tag}: a definition");
}

/// The refactoring client's repros: a static data member of a class template
/// specialization defined from the member's out-of-line definition (by an
/// implicit instantiation, an explicit instantiation of the member, and an
/// explicit instantiation of the class) is listed in `members(opening)`
/// without an extent, and is flagged (its instantiation kind) and linked
/// (its template link and pattern) as a variable template specialization is
/// (spec/ast.md §4.3, [temp.inst]/4, [temp.explicit]/2, /10).
#[test]
fn wp5090_instantiated_static_member_defs_are_flagged_and_linked() {
    use kiln_ast::templates::SpecKind;
    const BASE: &str = "\
namespace n {
template<class T> struct R { static int h; };
template<class T> int R<T>::h = 0;
}
";
    for (tag, tail, kind) in [
        ("implicit", "int u() { return n::R<int>::h; }", SpecKind::ImplicitInstantiation),
        ("member inst", "template int n::R<int>::h;", SpecKind::ExplicitInstantiationDefinition),
        ("class inst", "template struct n::R<int>;", SpecKind::ExplicitInstantiationDefinition),
    ] {
        let ast = parse(&format!("{BASE}{tail}\n"));
        let n = find_namespaces(&ast, "n")[0];
        check_instantiated_member_def(&ast, n, "h", kind, tag);
        assert_eq!(unwritten_members(&ast, n).len(), 1, "{tag}");
        assert_unwritten_members_are_linked(&ast, n, tag);
        assert_unwritten_members_are_linked(&ast, ast.tu, tag);
        assert_all_members_have_lexical_ctx(&ast, n);
    }
}

/// The same shape as a variable template specialization's (the code path
/// this mirrors): listed in the pattern's opening, without an extent, with
/// a template link and its instantiation kind.
#[test]
fn wp5090_variable_template_specialization_shape() {
    use kiln_ast::templates::SpecKind;
    for (tail, kind) in [
        ("int u() { return n::vt<int>; }", SpecKind::ImplicitInstantiation),
        ("template int n::vt<int>;", SpecKind::ExplicitInstantiationDefinition),
        ("extern template int n::vt<int>;", SpecKind::ExplicitInstantiationDeclaration),
    ] {
        let ast = parse(&format!("{WP5090_PRELUDE}{tail}\n"));
        let n = find_namespaces(&ast, "n")[0];
        let un = unwritten_members(&ast, n);
        assert_eq!(un.len(), 1, "{tail}");
        let (d, name) = &un[0];
        assert_eq!(name, "vt");
        assert_eq!(ast.spec_info(*d).map(|(_, s)| s.kind), Some(kind), "{tail}");
        assert_unwritten_members_are_linked(&ast, n, tail);
    }
}

/// Every kind of member reached through an out-of-line definition, each
/// way it can be instantiated, explicitly instantiated or specialized:
/// only static data members (also of a member class and of a member class
/// template's specialization) get an instantiated redeclaration in the
/// definition's opening. A member function, member function template,
/// member class or member enumeration is instantiated into its class's
/// declaration (no new declaration in the opening), and a member variable
/// template's specialization is listed in its class, as clang does.
#[test]
fn wp5090_member_kinds_and_instantiation_forms() {
    use kiln_ast::templates::SpecKind::{
        ExplicitInstantiationDefinition as Def, ImplicitInstantiation as Imp,
    };
    let cases: &[(&str, &[(&str, kiln_ast::templates::SpecKind)])] = &[
        ("int u() { return n::R<int>::h; }", &[("h", Imp)]),
        ("template int n::R<int>::h;", &[("h", Def)]),
        // [temp.explicit]/12: the declaration suppresses the definition.
        ("extern template int n::R<int>::h; int u() { return n::R<int>::h; }", &[]),
        ("extern template struct n::R<int>; int u() { return n::R<int>::h; }", &[]),
        (
            "extern template int n::R<int>::h; int u() { return n::R<int>::h; } \
             template int n::R<int>::h;",
            &[("h", Def)],
        ),
        (
            "extern template struct n::R<int>; int u() { return n::R<int>::h; } \
             template struct n::R<int>;",
            &[("h", Def), ("c", Def)],
        ),
        // A later explicit instantiation definition updates the member's
        // record, which the instantiated definition shares.
        ("int u() { return n::R<int>::h; } template int n::R<int>::h;", &[("h", Def)]),
        ("template struct n::R<int>;", &[("h", Def), ("c", Def)]),
        // [temp.expl.spec]: written in the TU, not instantiated.
        ("template<> int n::R<int>::h = 1; int u() { return n::R<int>::h; }", &[]),
        ("void u() { n::R<int>().f(); }", &[]),
        ("template void n::R<int>::f();", &[]),
        ("void u() { n::R<int>().g(1); }", &[]),
        ("template void n::R<int>::g<char>(char);", &[]),
        ("int u() { return n::R<int>::In{}.x; }", &[]),
        ("template struct n::R<int>::In;", &[]),
        ("int u() { return (int)n::R<int>::E::a; }", &[]),
        ("int u() { return n::R<int>::vm<char>; }", &[]),
        ("int u() { return n::R<int>::In2::c; }", &[("c", Imp)]),
        ("template int n::R<int>::In2::c;", &[("c", Def)]),
        ("int u() { return n::R<int>::M<char>::k; }", &[("k", Imp)]),
        ("template struct n::R<int>::M<char>;", &[("k", Def)]),
        ("int u() { return n::R<int>::Q<char>::z; }", &[("z", Imp)]),
        // Instantiated from a later opening: listed where the out-of-line
        // definition is written.
        ("namespace n { int u() { return R<int>::h; } }", &[("h", Imp)]),
    ];
    for &(tail, want) in cases {
        let ast = parse(&format!("{WP5090_PRELUDE}{tail}\n"));
        let n = find_namespaces(&ast, "n")[0];
        let got: Vec<String> = unwritten_members(&ast, n).into_iter().map(|(_, s)| s).collect();
        let names: Vec<String> = want.iter().map(|(s, _)| (*s).to_owned()).collect();
        assert_eq!(got, names, "{tail}");
        for &(name, kind) in want {
            check_instantiated_member_def(&ast, n, name, kind, tail);
        }
        for ctx in std::iter::once(ast.tu).chain(find_namespaces(&ast, "n")) {
            assert_unwritten_members_are_linked(&ast, ctx, tail);
        }
    }
    // [temp.explicit]/12: a member that might be usable in constant
    // expressions is still defined under an explicit instantiation
    // declaration, and its entry says so.
    for tail in [
        "extern template const int n::C<int>::k; int a[n::C<int>::k];",
        "extern template struct n::C<int>; int a[n::C<int>::k];",
    ] {
        let src = format!(
            "namespace n {{ template<class T> struct C {{ static const int k; }};\n\
             template<class T> const int C<T>::k = 7; }}\n{tail}\n"
        );
        let ast = parse(&src);
        let n = find_namespaces(&ast, "n")[0];
        let decl = kiln_ast::templates::SpecKind::ExplicitInstantiationDeclaration;
        check_instantiated_member_def(&ast, n, "k", decl, tail);
        assert_unwritten_members_are_linked(&ast, n, tail);
    }
    // The explicit specialization is written: an extent, no pattern.
    let ast = parse(&format!("{WP5090_PRELUDE}template<> int n::R<int>::h = 1;\n"));
    let spec = ast
        .members(ast.tu)
        .find(|&d| decl_name(&ast, d) == "h")
        .expect("explicit specialization in the TU");
    assert!(ast.decl_extent(spec).is_some());
    assert_eq!(ast.instantiated_from(spec), None);
    let first = ast.first(spec);
    assert_eq!(
        ast.member_spec_info(first).map(|(_, s)| s.kind),
        Some(kiln_ast::templates::SpecKind::ExplicitSpecialization)
    );
}

/// The flag and the link travel: PCH snapshot and C++20 module image (the
/// instantiated definition's template link is the payload's, carried
/// verbatim; the image importer re-runs the instantiation).
#[test]
fn wp5090_instantiated_member_def_round_trip_pch_and_bmi() {
    use kiln_ast::templates::SpecKind;
    const BODY: &str = "\
export namespace n {
template<class T> struct R { static int h; struct In2 { static int c; }; };
template<class T> int R<T>::h = 0;
template<class T> int R<T>::In2::c = 3;
}
export inline int u() { return n::R<int>::h + n::R<long>::In2::c; }
template int n::R<char>::h;
";
    // The image refuses a reference to a member of a member class of a
    // specialization (`R<long>::In2::c`, falling back to replay), so it
    // carries the static data members of `R` only.
    const IMAGE_BODY: &str = "\
export namespace n {
template<class T> struct R { static int h; };
template<class T> int R<T>::h = 0;
}
export inline int u() { return n::R<int>::h; }
template int n::R<char>::h;
";
    let check = |ast: &Ast, want: usize, tag: &str| {
        let n = find_namespaces(ast, "n")[0];
        let got: Vec<String> = unwritten_members(ast, n).into_iter().map(|(_, s)| s).collect();
        assert_eq!(got.len(), want, "{tag}: {got:?}");
        for d in unwritten_members(ast, n).into_iter().map(|(d, _)| d) {
            let first = ast.first(d);
            let kind = ast.member_spec_info(first).map(|(_, s)| s.kind).expect("member record");
            check_instantiated_member(ast, n, d, kind, tag);
            assert!(matches!(
                kind,
                SpecKind::ImplicitInstantiation | SpecKind::ExplicitInstantiationDefinition
            ));
        }
        assert_unwritten_members_are_linked(ast, n, tag);
        assert_unwritten_members_are_linked(ast, ast.tu, tag);
    };
    let plain = BODY.replace("export ", "");
    let ast = parse(&plain);
    check(&ast, 3, "direct");
    let bytes = kiln_snap::to_bytes(&ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("PCH snapshot decodes");
    check(&restored, 3, "pch-snapshot");

    let dir = std::env::temp_dir().join(format!("kiln-wp5090-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bmi = dir.join("m.kbm");
    let iface = format!("export module m;\n{IMAGE_BODY}");
    let (tu, cap, _) = parse_module(&iface, true, Vec::new());
    check(&tu.ast, 2, "interface");
    let image = tu.image.expect("declaration image");
    assert_eq!(image.fallback, None, "carried in the declaration image");
    let mut cap = cap.expect("capsule");
    cap.sections
        .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).unwrap();
    let user = "import m;\nint w() { return u() + n::R<int>::h + n::R<char>::h; }\n";
    let (imported, _, imports) = parse_module(user, false, vec![("m".to_owned(), bmi)]);
    assert_eq!(imports, vec![None], "module import must use the declaration image");
    let n = find_namespaces(&imported.ast, "n")[0];
    let carried = unwritten_members(&imported.ast, n);
    assert_eq!(carried.len(), 2, "bmi-image: {carried:?}");
    for (d, _) in carried {
        let first = imported.ast.first(d);
        let kind = imported.ast.member_spec_info(first).map(|(_, s)| s.kind).expect("record");
        check_instantiated_member(&imported.ast, n, d, kind, "bmi-image");
    }
    assert_unwritten_members_are_linked(&imported.ast, n, "bmi-image");
    let _ = std::fs::remove_dir_all(&dir);
}
