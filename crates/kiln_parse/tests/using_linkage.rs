//! Using-declaration shadows and language linkage as the `Ast` keeps them
//! after the translation unit, for tooling clients (spec/ast.md §4.2 and
//! §4.5; WP-2025): `Ast::using_shadows` / `Ast::shadow_using`
//! ([namespace.udecl], [enum.udecl], [class.inhctor.init]),
//! `Ast::language_linkage` ([dcl.link]), and how repeated
//! using-declarations and namespace aliases are kept ([namespace.udecl],
//! [namespace.alias]). Each test parses a TU, drops sema, and reads the
//! `Ast` alone.

use std::sync::Arc;

use kiln_ast::decl::{DeclKind, LinkageLang};
use kiln_ast::linkage::{LanguageLinkage, LanguageLinkageRecord, Linkage};
use kiln_ast::{Ast, DeclId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

/// The `Ast` of `src` (which must compile cleanly) and its interner.
fn parse(src: &str) -> (Ast, Arc<Interner>) {
    let interner = Arc::new(Interner::new());
    (parse_in(src, &interner), interner)
}

fn parse_in(src: &str, interner: &Arc<Interner>) -> Ast {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, interner, file, &engine, target, &opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    ast
}

/// The simple name of `d`.
fn name(ast: &Ast, i: &Interner, d: DeclId) -> String {
    ast.names.simple_spelling(ast.decls.get(d).name(), i).unwrap_or_default()
}

/// Every declaration of kind `kind` named `n`, in creation order.
fn all(ast: &Ast, i: &Interner, kind: DeclKind, n: &str) -> Vec<DeclId> {
    ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == kind && name(ast, i, d) == n).collect()
}

/// The only declaration of kind `kind` named `n`.
fn one(ast: &Ast, i: &Interner, kind: DeclKind, n: &str) -> DeclId {
    let v = all(ast, i, kind, n);
    assert_eq!(v.len(), 1, "{kind:?} {n}: {v:?}");
    v[0]
}

/// The kind of `d`'s semantic context.
fn ctx_kind(ast: &Ast, d: DeclId) -> DeclKind {
    ast.decls.get(ast.decls.get(d).ctx().expect("a context")).kind()
}

/// The shadows of `u`, checked against the reverse link, mapped to the
/// declarations they introduce.
fn targets(ast: &Ast, u: DeclId) -> Vec<DeclId> {
    ast.using_shadows(u)
        .map(|s| {
            assert_eq!(ast.shadow_using(s), Some(u), "reverse link of {s:?}");
            ast.using_target(s).expect("a shadow names its target")
        })
        .collect()
}

/// [namespace.udecl]/1, /2: a namespace-scope using-declarator introduces
/// one shadow per declaration lookup finds, in lookup order.
#[test]
fn namespace_scope_using() {
    let (ast, i) = parse(
        "namespace n { void f(); void f(int); int g; }\n\
         using n::f;\n\
         using n::g;\n",
    );
    let fs = all(&ast, &i, DeclKind::Function, "f");
    let g = one(&ast, &i, DeclKind::Var, "g");
    let uf = one(&ast, &i, DeclKind::Using, "f");
    let ug = one(&ast, &i, DeclKind::Using, "g");
    assert_eq!(targets(&ast, uf), fs);
    assert_eq!(targets(&ast, ug), vec![g]);
    for s in ast.using_shadows(uf) {
        assert_eq!(ast.decls.get(s).kind(), DeclKind::UsingShadow);
    }
    // A declaration that is no shadow has no using-declaration.
    assert_eq!(ast.shadow_using(g), None);
    assert_eq!(ast.using_shadows(g).len(), 0);
}

/// [namespace.udecl]/3, /14: a member using-declarator introduces the base
/// class members in the derived class; one hidden by a member of the
/// derived class stays in the list.
#[test]
fn class_scope_using() {
    let (ast, i) = parse(
        "struct B { void m(); void m(int); int x; };\n\
         struct D : B { using B::m; using B::x; void m(int); };\n",
    );
    let ms: Vec<DeclId> = all(&ast, &i, DeclKind::CXXMethod, "m");
    assert_eq!(ms.len(), 3);
    let x = one(&ast, &i, DeclKind::Field, "x");
    let um = one(&ast, &i, DeclKind::Using, "m");
    let ux = one(&ast, &i, DeclKind::Using, "x");
    assert_eq!(ctx_kind(&ast, um), DeclKind::CXXRecord);
    assert_eq!(targets(&ast, um), ms[..2].to_vec());
    assert_eq!(targets(&ast, ux), vec![x]);
}

/// [enum.udecl]/2: a using-enum-declarator introduces the enumerator
/// names, at namespace and at class scope.
#[test]
fn using_enum() {
    let (ast, i) = parse(
        "enum class E { a, b, c };\n\
         namespace n { using enum E; }\n\
         struct S { using enum E; };\n",
    );
    let es: Vec<DeclId> =
        ["a", "b", "c"].iter().map(|n| one(&ast, &i, DeclKind::EnumConstant, n)).collect();
    let ues = all(&ast, &i, DeclKind::UsingEnum, "");
    let ues: Vec<DeclId> = if ues.is_empty() {
        ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::UsingEnum).collect()
    } else {
        ues
    };
    assert_eq!(ues.len(), 2);
    assert_eq!(ctx_kind(&ast, ues[0]), DeclKind::Namespace);
    assert_eq!(ctx_kind(&ast, ues[1]), DeclKind::CXXRecord);
    for u in ues {
        assert_eq!(targets(&ast, u), es);
    }
}

/// [namespace.udecl]/3, /14, [class.inhctor.init]: `using B::B;`
/// introduces one constructor shadow per constructor of `B` lookup finds,
/// the implicit copy and move constructors included ([over.match.funcs]/9
/// excludes those from overload resolution, not from the declaration).
/// One a later constructor of the derived class hides stays in the list.
#[test]
fn inheriting_constructors() {
    let (ast, i) = parse(
        "struct B { B(int); B(double); B(char); };\n\
         struct D : B { using B::B; D(char); };\n\
         D d(1);\n",
    );
    let b = one(&ast, &i, DeclKind::CXXRecord, "B");
    let dd = one(&ast, &i, DeclKind::CXXRecord, "D");
    let in_class = |kind: DeclKind, class: DeclId| -> Vec<DeclId> {
        ast.decls
            .ids()
            .filter(|&d| ast.decls.get(d).kind() == kind && ast.decls.get(d).ctx() == Some(class))
            .collect()
    };
    let ctors = in_class(DeclKind::CXXConstructor, b);
    assert_eq!(ctors.len(), 5, "three written, the implicit copy and move");
    let us = in_class(DeclKind::Using, dd);
    assert_eq!(us.len(), 1);
    let u = us[0];
    for s in ast.using_shadows(u) {
        assert_eq!(ast.decls.get(s).kind(), DeclKind::ConstructorUsingShadow);
        assert_eq!(ast.decls.get(s).ctx(), Some(dd));
    }
    assert_eq!(targets(&ast, u), ctors);
}

/// [temp.res.general]/5, [temp.inst]/3: a dependent using-declarator
/// introduces nothing; the using-declaration its instantiation makes in
/// the specialization has the shadows.
#[test]
fn dependent_using() {
    let (ast, i) = parse(
        "template<class T> struct D : T { using T::m; };\n\
         struct B { void m(); void m(int); };\n\
         D<B> d;\n\
         void use() { d.m(); }\n",
    );
    let pattern = one(&ast, &i, DeclKind::UnresolvedUsingValue, "m");
    assert_eq!(ast.using_shadows(pattern).len(), 0);
    let u = one(&ast, &i, DeclKind::Using, "m");
    // The specialization `D<B>`, not the pattern.
    assert_eq!(ctx_kind(&ast, u), DeclKind::CXXRecord);
    assert_ne!(ast.decls.get(u).ctx(), ast.decls.get(pattern).ctx());
    assert_eq!(targets(&ast, u), all(&ast, &i, DeclKind::CXXMethod, "m"));
}

/// [namespace.udecl]/1, [temp.variadic]/5: a pack of using-declarators
/// expands at instantiation into one using-declaration per element, each
/// with the shadows of its own base.
#[test]
fn using_declarator_pack() {
    let (ast, i) = parse(
        "struct A { void g(int); };\n\
         struct B { void g(double); };\n\
         template<class... Ts> struct O : Ts... { using Ts::g...; };\n\
         O<A, B> o;\n\
         void use() { o.g(1); o.g(1.0); }\n",
    );
    let gs = all(&ast, &i, DeclKind::CXXMethod, "g");
    assert_eq!(gs.len(), 2);
    let us = all(&ast, &i, DeclKind::Using, "g");
    assert_eq!(us.len(), 2, "one per pack element");
    for (&u, &g) in us.iter().zip(&gs) {
        assert_eq!(targets(&ast, u), vec![g]);
    }
}

/// [namespace.udecl]/1 at block scope, in a function template body: the
/// pattern's using-declaration has its shadow, and so has each
/// instantiation's.
#[test]
fn block_scope_using_in_template() {
    let (ast, i) = parse(
        "namespace n { int h(int); }\n\
         template<class T> int call(T t) { using n::h; return h(t); }\n\
         int k = call(1);\n",
    );
    let h = one(&ast, &i, DeclKind::Function, "h");
    let us = all(&ast, &i, DeclKind::Using, "h");
    assert!(!us.is_empty());
    for u in us {
        assert_eq!(ctx_kind(&ast, u), DeclKind::Function);
        assert_eq!(targets(&ast, u), vec![h]);
    }
}

/// [namespace.udecl], [namespace.alias] (KQ1 Q14): two using-declarations
/// of one name, and two namespace aliases of one name, are separate
/// declarations, never chained as redeclarations: neither is an entity
/// ([basic.pre]/3); each denotes the same entity.
#[test]
fn repeated_using_and_alias() {
    let (ast, i) = parse(
        "namespace n { void f(); }\n\
         using n::f;\n\
         using n::f;\n\
         namespace a = n;\n\
         namespace a = n;\n",
    );
    let f = one(&ast, &i, DeclKind::Function, "f");
    let us = all(&ast, &i, DeclKind::Using, "f");
    assert_eq!(us.len(), 2);
    for &u in &us {
        assert_eq!(ast.first(u), u);
        assert_eq!(ast.prev(u), None);
    }
    let shadows: Vec<DeclId> = us.iter().flat_map(|&u| ast.using_shadows(u)).collect();
    assert_eq!(shadows.len(), 2, "each using-declaration has its own shadow");
    assert_ne!(shadows[0], shadows[1]);
    for (&s, &u) in shadows.iter().zip(&us) {
        assert_eq!(ast.shadow_using(s), Some(u));
        assert_eq!(ast.first(s), s);
        assert_eq!(ast.strip_shadow(s), f);
    }
    let aliases = all(&ast, &i, DeclKind::NamespaceAlias, "a");
    assert_eq!(aliases.len(), 2);
    let n = one(&ast, &i, DeclKind::Namespace, "n");
    for &a in &aliases {
        assert_eq!(ast.first(a), a);
        assert_eq!(ast.prev(a), None);
        assert_eq!(ast.resolve_alias(a), n);
    }
}

/// The language linkage of the function or variable named `n`, from
/// every declaration of it.
fn lang(ast: &Ast, i: &Interner, kind: DeclKind, n: &str) -> LanguageLinkage {
    let ds = all(ast, i, kind, n);
    assert!(!ds.is_empty(), "no {kind:?} {n}");
    let l = ast.language_linkage(ds[0]);
    for &d in &ds[1..] {
        assert_eq!(ast.language_linkage(d), l, "{n}: redeclarations agree");
    }
    l
}

/// [dcl.link]/2, /4: declarations in an `extern "C"` block and an
/// `extern "C"` declaration have C language linkage; others C++.
#[test]
fn extern_c_block_and_declaration() {
    let (ast, i) = parse(
        "extern \"C\" { void cf(); int cv; }\n\
         extern \"C\" void cd();\n\
         extern \"C\" int cdv;\n\
         void plain();\n\
         int plainv;\n",
    );
    assert_eq!(lang(&ast, &i, DeclKind::Function, "cf"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "cv"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "cd"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "cdv"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "plain"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "plainv"), LanguageLinkage::Cxx);
}

/// [dcl.link]/6: a redeclaration without a linkage specification takes
/// the language linkage of the first declaration.
#[test]
fn redeclaration_inherits_language_linkage() {
    let (ast, i) = parse(
        "extern \"C\" void r();\n\
         void r();\n\
         void r() {}\n\
         extern \"C\" int rv;\n\
         extern int rv;\n",
    );
    assert_eq!(all(&ast, &i, DeclKind::Function, "r").len(), 3);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "r"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "rv"), LanguageLinkage::C);
}

/// [dcl.link]/4: the innermost linkage specification decides; an
/// `extern "C++"` nested in an `extern "C"` gives C++ language linkage.
#[test]
fn nested_extern_cxx() {
    let (ast, i) = parse(
        "extern \"C\" {\n\
           extern \"C++\" { void cpp(); int cppv; }\n\
           extern \"C++\" void cpp2();\n\
           void c();\n\
         }\n",
    );
    assert_eq!(lang(&ast, &i, DeclKind::Function, "cpp"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "cppv"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "cpp2"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "c"), LanguageLinkage::C);
}

/// [dcl.link]/4, [basic.link]/6: a block-scope `extern` declaration has
/// the language linkage of the linkage specification around it; a local
/// variable has no linkage and so none.
#[test]
fn block_scope_extern() {
    let (ast, i) = parse(
        "extern \"C\" void outer() { extern void blk(); extern int blkv; int local = 0; (void)local; }\n\
         void cxx_outer() { extern void blk2(); }\n",
    );
    assert_eq!(lang(&ast, &i, DeclKind::Function, "outer"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "blk"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "blkv"), LanguageLinkage::C);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "blk2"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "local"), LanguageLinkage::None);
    // The language rule reflection's `has_external_linkage` reads.
    assert_eq!(ast.linkage(one(&ast, &i, DeclKind::Function, "blk2")), Linkage::External);
    assert_eq!(ast.linkage(one(&ast, &i, DeclKind::Var, "blkv")), Linkage::External);
    assert_eq!(ast.linkage(one(&ast, &i, DeclKind::Var, "local")), Linkage::None);
}

/// The linkage of every declaration of kind `kind` named `n`, checked to
/// agree across redeclarations.
fn link(ast: &Ast, i: &Interner, kind: DeclKind, n: &str) -> Linkage {
    let ds = all(ast, i, kind, n);
    assert!(!ds.is_empty(), "no {kind:?} {n}");
    let l = ast.linkage(ds[0]);
    for &d in &ds[1..] {
        assert_eq!(ast.linkage(d), l, "{n}: redeclarations agree");
    }
    l
}

/// [basic.link]/4, /6, [dcl.meaning.general]/3.5 (WP-2623): a block-scope
/// function or `extern` declaration declares a member of the innermost
/// enclosing namespace, so it is internal in a function (a member
/// function included) of an unnamed namespace, external in a `static`
/// function outside one, and takes the linkage of an earlier declaration
/// it redeclares.
#[test]
fn block_scope_extern_in_unnamed_namespace() {
    let (ast, i) = parse(
        "namespace { void g() { extern int v; extern void h(); }\n\
           struct A { void m() { extern int mv; } }; }\n\
         static void s() { extern int sv; extern void sh(); }\n\
         static int pv; void p() { extern int pv; }\n\
         namespace N { namespace { void q() { extern int nv; } } }\n",
    );
    assert_eq!(link(&ast, &i, DeclKind::Var, "v"), Linkage::Internal);
    assert_eq!(link(&ast, &i, DeclKind::Function, "h"), Linkage::Internal);
    assert_eq!(link(&ast, &i, DeclKind::Var, "mv"), Linkage::Internal);
    assert_eq!(link(&ast, &i, DeclKind::Var, "nv"), Linkage::Internal);
    assert_eq!(link(&ast, &i, DeclKind::Var, "sv"), Linkage::External);
    assert_eq!(link(&ast, &i, DeclKind::Function, "sh"), Linkage::External);
    assert_eq!(all(&ast, &i, DeclKind::Var, "pv").len(), 2);
    assert_eq!(link(&ast, &i, DeclKind::Var, "pv"), Linkage::Internal);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "v"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "sv"), LanguageLinkage::Cxx);
}

/// [basic.link]/4, [dcl.link]/4 (WP-2624): a function or variable of an
/// unnamed namespace first declared in an `extern "C"` context (a
/// block-scope `extern` one in an `extern "C"` function included) has
/// external linkage and C language linkage, as in clang and as the
/// mangler says; one not in an `extern "C"` context is internal.
#[test]
fn extern_c_in_unnamed_namespace() {
    let (ast, i) = parse(
        "namespace { extern \"C\" void f(); extern \"C\" int x; void plain();\n\
           extern \"C\" void k() { extern int w; extern void m(); } }\n\
         extern \"C\" { namespace { void cf(); } }\n\
         extern \"C\" void f3(); namespace { extern \"C\" void f3(); }\n",
    );
    for (kind, n) in [
        (DeclKind::Function, "f"),
        (DeclKind::Var, "x"),
        (DeclKind::Function, "k"),
        (DeclKind::Var, "w"),
        (DeclKind::Function, "m"),
        (DeclKind::Function, "cf"),
        (DeclKind::Function, "f3"),
    ] {
        assert_eq!(link(&ast, &i, kind, n), Linkage::External, "{n}");
        assert_eq!(lang(&ast, &i, kind, n), LanguageLinkage::C, "{n}");
        assert!(all(&ast, &i, kind, n).iter().all(|&d| ast.is_extern_c(d)), "{n}");
    }
    assert_eq!(link(&ast, &i, DeclKind::Function, "plain"), Linkage::Internal);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "plain"), LanguageLinkage::None);
}

/// [dcl.link]/5: a C language linkage is ignored for class members; a
/// static data member and a member function in an `extern "C"` block
/// have C++ language linkage.
#[test]
fn static_member_is_cxx() {
    let (ast, i) = parse(
        "extern \"C\" {\n\
           struct S { static int sm; static void sf(); void mf(); int field; };\n\
         }\n\
         int S::sm = 0;\n",
    );
    assert_eq!(lang(&ast, &i, DeclKind::Var, "sm"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::CXXMethod, "sf"), LanguageLinkage::Cxx);
    assert_eq!(lang(&ast, &i, DeclKind::CXXMethod, "mf"), LanguageLinkage::Cxx);
    // A non-static data member is no variable ([dcl.link]/1).
    assert_eq!(lang(&ast, &i, DeclKind::Field, "field"), LanguageLinkage::None);
}

/// [dcl.link]/1: only functions and variables whose names have external
/// linkage have a language linkage: types, namespaces, enumerators and
/// names with internal linkage have none.
#[test]
fn no_language_linkage() {
    let (ast, i) = parse(
        "extern \"C\" {\n\
           struct T { int x; };\n\
           enum En { e };\n\
           static void sfn();\n\
           static int sv;\n\
         }\n\
         namespace ns {}\n\
         void use(int p) { (void)p; }\n",
    );
    assert_eq!(lang(&ast, &i, DeclKind::CXXRecord, "T"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::EnumConstant, "e"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "sfn"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::Var, "sv"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::Namespace, "ns"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::ParmVar, "p"), LanguageLinkage::None);
    assert_eq!(lang(&ast, &i, DeclKind::Function, "use"), LanguageLinkage::Cxx);
}

/// WP-3921: internal-linkage entities (`__attribute__((internal_linkage))`,
/// `static`, `const` variable in braced `extern "C"`) do not join the TU-wide
/// `extern "C"` redeclaration table; declarations of the same name in
/// different namespaces remain distinct entities.
#[test]
fn extern_c_internal_linkage_separate_entities() {
    let (ast, i) = parse(
        "extern \"C\" {\n\
           namespace A {\n\
             __attribute__((internal_linkage)) void f() {}\n\
             __attribute__((internal_linkage)) int v = 1;\n\
             const int c = 1;\n\
           }\n\
           namespace B {\n\
             __attribute__((internal_linkage)) void f() {}\n\
             __attribute__((internal_linkage)) int v = 2;\n\
             const int c = 2;\n\
           }\n\
         }\n",
    );
    let fs = all(&ast, &i, DeclKind::Function, "f");
    assert_eq!(fs.len(), 2);
    assert_ne!(ast.first(fs[0]), ast.first(fs[1]));
    let vs = all(&ast, &i, DeclKind::Var, "v");
    assert_eq!(vs.len(), 2);
    assert_ne!(ast.first(vs[0]), ast.first(vs[1]));
    let cs = all(&ast, &i, DeclKind::Var, "c");
    assert_eq!(cs.len(), 2);
    assert_ne!(ast.first(cs[0]), ast.first(cs[1]));
}

/// WP-3922: a friend function declared inside a class in `extern "C"` chains
/// with an `extern "C"` declaration of the same name in another namespace in
/// either order; a friend outside `extern "C"` stays unchained.
#[test]
fn extern_c_friend_chained() {
    let (ast, i) = parse(
        "namespace a { extern \"C\" { struct S { friend void cf(int); }; } }\n\
         namespace b { extern \"C\" void cf(int) {} }\n\
         namespace c { extern \"C\" void cf2(int) {} }\n\
         namespace d { extern \"C\" { struct S2 { friend void cf2(int); }; } }\n\
         namespace e { struct NonC { friend void nc(int); }; }\n\
         namespace f { extern \"C\" void nc(int) {} }\n",
    );
    let friend_first = all(&ast, &i, DeclKind::Function, "cf");
    assert_eq!(friend_first.len(), 2);
    assert_eq!(ast.first(friend_first[0]), ast.first(friend_first[1]));
    assert_eq!(ast.redecls_of(friend_first[0]).count(), 2);

    let def_first = all(&ast, &i, DeclKind::Function, "cf2");
    assert_eq!(def_first.len(), 2);
    assert_eq!(ast.first(def_first[0]), ast.first(def_first[1]));
    assert_eq!(ast.redecls_of(def_first[0]).count(), 2);

    let ncs = all(&ast, &i, DeclKind::Function, "nc");
    assert_eq!(ncs.len(), 2);
    assert_ne!(ast.first(ncs[0]), ast.first(ncs[1]));
}

/// WP-3923: block-scope `extern` variables and block-scope function
/// declarations inside `extern "C"` chain with `extern "C"` declarations in
/// other namespaces in either order; non-`extern "C"` block-scope `extern`
/// stays unchained.
#[test]
fn extern_c_block_scope_chained() {
    let (ast, i) = parse(
        "namespace a { extern \"C\" { struct S { int m() { extern int cv; return cv; } }; } }\n\
         namespace b { extern \"C\" int cv = 1; }\n\
         namespace c { extern \"C\" int cv2 = 2; }\n\
         namespace d { extern \"C\" { struct S2 { int m() { extern int cv2; return cv2; } }; } }\n\
         namespace e { extern \"C\" { struct S3 { int m() { extern int cf(); return cf(); } }; } }\n\
         namespace f { extern \"C\" int cf() { return 3; } }\n\
         namespace g { extern \"C\" int cf2() { return 4; } }\n\
         namespace h { extern \"C\" { struct S4 { int m() { extern int cf2(); return cf2(); } }; } }\n\
         namespace nc1 { struct S { int m() { extern int non_c; return non_c; } }; }\n\
         namespace nc2 { int non_c = 5; }\n",
    );
    for name_str in ["cv", "cv2"] {
        let vs = all(&ast, &i, DeclKind::Var, name_str);
        assert_eq!(vs.len(), 2, "{name_str}");
        assert_eq!(ast.first(vs[0]), ast.first(vs[1]), "{name_str}");
        assert_eq!(ast.redecls_of(vs[0]).count(), 2, "{name_str}");
    }
    for name_str in ["cf", "cf2"] {
        let fs = all(&ast, &i, DeclKind::Function, name_str);
        assert_eq!(fs.len(), 2, "{name_str}");
        assert_eq!(ast.first(fs[0]), ast.first(fs[1]), "{name_str}");
        assert_eq!(ast.redecls_of(fs[0]).count(), 2, "{name_str}");
    }
    let ncs = all(&ast, &i, DeclKind::Var, "non_c");
    assert_eq!(ncs.len(), 2);
    assert_ne!(ast.first(ncs[0]), ast.first(ncs[1]));
}

/// Parse `src` allowing diagnostics (for testing AST invariants on
/// warning/error cases such as inline-namespace reopenings).
fn parse_with_diags(src: &str) -> (Ast, Arc<Interner>, Vec<String>) {
    let interner = Arc::new(Interner::new());
    let (ast, diags) = {
        let sm = SourceManager::new();
        let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
        let sink = MemorySink::new();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let opts = ParseOptions::default();
        let target = Target::for_arch(Arch::X86_64);
        let ast = parse_file(&sm, &interner, file, &engine, target, &opts);
        let diags = sink.take().iter().map(|d| d.message.clone()).collect();
        (ast, diags)
    };
    (ast, interner, diags)
}

/// [namespace.def.general]/3 (WP-3935): `Ast::is_inline_namespace` across
/// reopenings, nested inline namespaces, and non-namespaces.
#[test]
fn is_inline_namespace_parsed() {
    // Clean cases: first-and-second inline, never inline, nested inline,
    // C++20 `P::inline Q`, non-namespaces.
    let (ast, i) = parse(
        "inline namespace A {} inline namespace A {}\n\
         namespace C {} namespace C {}\n\
         namespace Outer { inline namespace Inner {} }\n\
         inline namespace Outer2 { namespace Inner2 {} }\n\
         inline namespace Outer3 { inline namespace Inner3 {} }\n\
         namespace P::inline Q {}\n\
         struct S {};\n\
         void f();\n\
         namespace AliasA = A;\n",
    );
    let as_ = all(&ast, &i, DeclKind::Namespace, "A");
    assert_eq!(as_.len(), 2);
    assert!(ast.is_inline_namespace(as_[0]));
    assert!(ast.is_inline_namespace(as_[1]));

    let cs = all(&ast, &i, DeclKind::Namespace, "C");
    assert_eq!(cs.len(), 2);
    assert!(!ast.is_inline_namespace(cs[0]));
    assert!(!ast.is_inline_namespace(cs[1]));

    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Outer")));
    assert!(ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Inner")));
    assert!(ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Outer2")));
    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Inner2")));
    assert!(ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Outer3")));
    assert!(ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Inner3")));
    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "P")));
    assert!(ast.is_inline_namespace(one(&ast, &i, DeclKind::Namespace, "Q")));

    assert!(!ast.is_inline_namespace(ast.tu));
    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::CXXRecord, "S")));
    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::Function, "f")));
    assert!(!ast.is_inline_namespace(one(&ast, &i, DeclKind::NamespaceAlias, "AliasA")));

    // Inline only on the first opening (reopened without `inline`: warning
    // emitted, both openings report inline).
    let (warn_ast, warn_interner, warn_diags) =
        parse_with_diags("inline namespace A {} namespace A {}\n");
    assert!(!warn_diags.is_empty(), "expected -Winline-namespace-reopened-noninline");
    let openings_w = all(&warn_ast, &warn_interner, DeclKind::Namespace, "A");
    assert_eq!(openings_w.len(), 2);
    assert!(warn_ast.is_inline_namespace(openings_w[0]));
    assert!(warn_ast.is_inline_namespace(openings_w[1]));

    // Inline only on a later opening (error per [namespace.def.general]/3:
    // the namespace remains non-inline, so both openings report false).
    let (err_ast, err_interner, err_diags) =
        parse_with_diags("namespace B {} inline namespace B {}\n");
    assert!(!err_diags.is_empty(), "expected inline-namespace mismatch error");
    let openings_e = all(&err_ast, &err_interner, DeclKind::Namespace, "B");
    assert_eq!(openings_e.len(), 2);
    assert!(!err_ast.is_inline_namespace(openings_e[0]));
    assert!(!err_ast.is_inline_namespace(openings_e[1]));
}

/// [namespace.alias] (WP-3937): `Ast::alias_chain` over multi-hop chains,
/// reopenings, cross-namespace aliases, inline namespaces, and non-aliases.
#[test]
fn alias_chain_parsed() {
    let (ast, interner) = parse(
        "namespace A {}\n\
         namespace B = A;\n\
         namespace C = B;\n\
         namespace D = C;\n\
         namespace R {} namespace R {}\n\
         namespace RB = R;\n\
         namespace RC = RB;\n\
         namespace R {}\n\
         namespace N1 { namespace Target {} }\n\
         namespace N2 { namespace Mid = N1::Target; }\n\
         namespace N3 { namespace Top = N2::Mid; }\n\
         namespace Outer { inline namespace Inl { namespace Leaf {} namespace InlA = Leaf; } namespace OuterA = InlA; }\n\
         struct S {};\n\
         void fn_decl();\n",
    );

    // 3-hop chain and 1-hop chain.
    let ns_a = one(&ast, &interner, DeclKind::Namespace, "A");
    let alias_b = one(&ast, &interner, DeclKind::NamespaceAlias, "B");
    let alias_c = one(&ast, &interner, DeclKind::NamespaceAlias, "C");
    let alias_d = one(&ast, &interner, DeclKind::NamespaceAlias, "D");
    assert_eq!(ast.alias_chain(alias_b).collect::<Vec<_>>(), vec![ns_a]);
    assert_eq!(ast.alias_chain(alias_c).collect::<Vec<_>>(), vec![alias_b, ns_a]);
    assert_eq!(ast.alias_chain(alias_d).collect::<Vec<_>>(), vec![alias_c, alias_b, ns_a]);
    for alias in [alias_b, alias_c, alias_d] {
        assert_eq!(ast.alias_chain(alias).last(), Some(ast.resolve_alias(alias)));
    }

    // Reopenings: final element is canonical `first(R)`, matching `resolve_alias`.
    let rs = all(&ast, &interner, DeclKind::Namespace, "R");
    assert_eq!(rs.len(), 3);
    let rb = one(&ast, &interner, DeclKind::NamespaceAlias, "RB");
    let rc = one(&ast, &interner, DeclKind::NamespaceAlias, "RC");
    assert_eq!(ast.alias_chain(rb).collect::<Vec<_>>(), vec![rs[0]]);
    assert_eq!(ast.alias_chain(rc).collect::<Vec<_>>(), vec![rb, rs[0]]);
    assert_eq!(ast.resolve_alias(rc), rs[0]);
    assert_eq!(ast.resolve_alias(rs[1]), rs[0]);
    assert_eq!(ast.alias_chain(rs[1]).collect::<Vec<_>>(), Vec::<DeclId>::new());

    // Cross-namespace aliases.
    let target = one(&ast, &interner, DeclKind::Namespace, "Target");
    let mid = one(&ast, &interner, DeclKind::NamespaceAlias, "Mid");
    let top = one(&ast, &interner, DeclKind::NamespaceAlias, "Top");
    assert_eq!(ast.alias_chain(top).collect::<Vec<_>>(), vec![mid, target]);
    assert_eq!(ast.resolve_alias(top), target);

    // Aliases inside an inline namespace.
    let leaf = one(&ast, &interner, DeclKind::Namespace, "Leaf");
    let inl_a = one(&ast, &interner, DeclKind::NamespaceAlias, "InlA");
    let outer_a = one(&ast, &interner, DeclKind::NamespaceAlias, "OuterA");
    assert_eq!(ast.alias_chain(outer_a).collect::<Vec<_>>(), vec![inl_a, leaf]);
    assert_eq!(ast.resolve_alias(outer_a), leaf);

    // Non-aliases yield empty.
    for non_alias in [
        ast.tu,
        ns_a,
        one(&ast, &interner, DeclKind::CXXRecord, "S"),
        one(&ast, &interner, DeclKind::Function, "fn_decl"),
    ] {
        assert_eq!(ast.alias_chain(non_alias).collect::<Vec<_>>(), Vec::<DeclId>::new());
    }
}

/// (WP-3945): `Ast::is_file_context` on parsed declarations across TU,
/// namespace, `extern "C"`, `export {}`, classes (including out-of-line
/// definitions), functions (locals, params, block-scope externs), enums /
/// enumerators, and unqualified hidden friends vs `Friend` nodes.
#[test]
fn is_file_context_parsed() {
    let (ast, interner) = parse(
        "int g_var;\n\
         void g_fn();\n\
         namespace N {\n\
           int n_var;\n\
           extern \"C\" { void c_fn(); int c_var; }\n\
           struct S {\n\
             int field;\n\
             static int sm;\n\
             void method();\n\
             struct Nested {};\n\
             enum InnerEnum { InnerVal };\n\
             friend void hidden_friend(S) {}\n\
             friend void declared_friend();\n\
           };\n\
           int S::sm = 0;\n\
           void S::method() {}\n\
         }\n\
         enum E { EnumVal };\n\
         enum class SE { ScopedVal };\n\
         void outer_fn(int param) {\n\
           int local_var = param;\n\
           extern int block_ext_var;\n\
           extern void block_ext_fn();\n\
           (void)local_var;\n\
         }\n",
    );

    // TU, namespaces, namespace-scope decls, `extern "C"` decls -> true.
    assert!(ast.is_file_context(ast.tu));
    for (kind, spelling) in [
        (DeclKind::Var, "g_var"),
        (DeclKind::Function, "g_fn"),
        (DeclKind::Namespace, "N"),
        (DeclKind::Var, "n_var"),
        (DeclKind::Function, "c_fn"),
        (DeclKind::Var, "c_var"),
        (DeclKind::CXXRecord, "S"),
        (DeclKind::Enum, "E"),
        (DeclKind::Enum, "SE"),
        (DeclKind::Function, "outer_fn"),
        // Unqualified friend functions have the enclosing namespace as their
        // semantic context (even though their lexical context is `S`).
        (DeclKind::Function, "hidden_friend"),
        (DeclKind::Function, "declared_friend"),
    ] {
        let d = one(&ast, &interner, kind, spelling);
        assert!(ast.is_file_context(d), "expected file context for {kind:?} {spelling}");
    }

    // Class members (in-class and out-of-line definitions), function locals /
    // params / block-scope externs, enumerators -> false.
    for (kind, spelling) in [
        (DeclKind::Field, "field"),
        (DeclKind::CXXRecord, "Nested"),
        (DeclKind::Enum, "InnerEnum"),
        (DeclKind::EnumConstant, "InnerVal"),
        (DeclKind::EnumConstant, "EnumVal"),
        (DeclKind::EnumConstant, "ScopedVal"),
        (DeclKind::ParmVar, "param"),
        (DeclKind::Var, "local_var"),
        (DeclKind::Var, "block_ext_var"),
        (DeclKind::Function, "block_ext_fn"),
    ] {
        let d = one(&ast, &interner, kind, spelling);
        assert!(!ast.is_file_context(d), "expected non-file context for {kind:?} {spelling}");
    }
    // Both in-class declarations and out-of-line definitions of class members
    // have the class as their semantic context.
    for (kind, spelling) in [(DeclKind::Var, "sm"), (DeclKind::CXXMethod, "method")] {
        let decls = all(&ast, &interner, kind, spelling);
        assert_eq!(decls.len(), 2, "{spelling}");
        for d in decls {
            assert!(!ast.is_file_context(d), "member {spelling} decl {d:?}");
        }
    }
    // `Friend` nodes themselves belong to the befriending class -> false.
    let friends: Vec<DeclId> =
        ast.decls.ids().filter(|&d| ast.decls.get(d).kind() == DeclKind::Friend).collect();
    assert_eq!(friends.len(), 2);
    for fr in friends {
        assert!(!ast.is_file_context(fr), "Friend node {fr:?} should not be file context");
    }

    // `export { ... }` and `export` declarations at TU and namespace scope -> true.
    let (mod_ast, mod_i) = parse(
        "export module m_file_ctx;\n\
         export int exp_top;\n\
         export { int exp_blk; }\n\
         namespace M { export { extern \"C\" { void exp_c_fn(); } } }\n",
    );
    for (kind, spelling) in [
        (DeclKind::Var, "exp_top"),
        (DeclKind::Var, "exp_blk"),
        (DeclKind::Namespace, "M"),
        (DeclKind::Function, "exp_c_fn"),
    ] {
        let d = one(&mod_ast, &mod_i, kind, spelling);
        assert!(mod_ast.is_file_context(d), "expected file context for exported {spelling}");
    }
}

/// WP-3927: block-scope function declarations inside template instantiations
/// (ordinary functions, `extern` functions, hidden friends, member functions of
/// class templates, generic lambdas, differing parameter names, overloads, and
/// block-scope `extern` variables) chain onto their namespace-scope entity in
/// either order.
#[test]
fn block_scope_function_decl_in_instantiation_chained() {
    let (ast, i) = parse(
        "int g(int x) { return x + 1; }\n\
         int g(long x) { return x + 2; }\n\
         template <class T> int t(T v) {\n\
           int g(T y);\n\
           struct L { static int call(T x) { return g(x); } };\n\
           return g(v) + L::call(v);\n\
         }\n\
         int use_t() { return t(1) + t(1L); }\n\
         template <class T> int f_after(T x) {\n\
           extern T h_after(T param_a);\n\
           return h_after(x);\n\
         }\n\
         template int f_after<int>(int);\n\
         int h_after(int param_b) { return param_b + 1; }\n\
         struct H { friend int hf(H); };\n\
         template <class T> int call_hf(T x) { int hf(T); return hf(x); }\n\
         template int call_hf<H>(H);\n\
         int hf(H) { return 9; }\n\
         int mem_fn(int a) { return a + 10; }\n\
         template <class T> struct Box {\n\
           int run(T x) { extern int mem_fn(T b); return mem_fn(x); }\n\
         };\n\
         template struct Box<int>;\n\
         int lam_fn(int a) { return a + 20; }\n\
         int use_glam() {\n\
           auto L = [](auto x) { extern int lam_fn(decltype(x) b); return lam_fn(x); };\n\
           return L(1);\n\
         }\n\
         int gv = 42;\n\
         template <class T> T read_gv() { extern T gv; return gv; }\n\
         template int read_gv<int>();\n",
    );

    // Overloaded `g`: `g(int)` chains only with `g(int)`, `g(long)` only with `g(long)`.
    let g_nondep: Vec<DeclId> = all(&ast, &i, DeclKind::Function, "g")
        .into_iter()
        .filter(|&d| ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t)))
        .collect();
    assert_eq!(g_nondep.len(), 4, "2 namespace-scope + 2 instantiated g decls: {g_nondep:?}");
    let (g_int_def, g_long_def, g_int_inst, g_long_inst) =
        (g_nondep[0], g_nondep[1], g_nondep[2], g_nondep[3]);
    assert_eq!(ast.first(g_int_inst), ast.first(g_int_def));
    assert_eq!(ast.definition(g_int_inst), Some(g_int_def));
    assert_eq!(ast.first(g_long_inst), ast.first(g_long_def));
    assert_eq!(ast.definition(g_long_inst), Some(g_long_def));
    assert_ne!(ast.first(g_int_inst), ast.first(g_long_inst));

    for (fname, expect_nondep) in [("h_after", 2usize), ("mem_fn", 2), ("lam_fn", 2), ("hf", 3)] {
        let fs: Vec<DeclId> = all(&ast, &i, DeclKind::Function, fname)
            .into_iter()
            .filter(|&d| ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t)))
            .collect();
        assert_eq!(fs.len(), expect_nondep, "{fname}: {fs:?}");
        let first = ast.first(fs[0]);
        for &d in &fs[1..] {
            assert_eq!(ast.first(d), first, "{fname} chain broken at {d:?}");
            assert!(ast.definition(d).is_some(), "{fname} definition missing at {d:?}");
        }
        assert_eq!(ast.redecls_of(first).count(), expect_nondep, "{fname} chain len");
    }

    let gvs = all(&ast, &i, DeclKind::Var, "gv");
    let gv_def = gvs[0];
    let gv_inst = *gvs.last().expect("instantiated gv");
    assert_eq!(ast.first(gv_inst), ast.first(gv_def));
    assert!(ast.is_var_definition(gv_def));
}

/// WP-3927: block-scope overloaded operator and literal-operator declarations
/// (including local-class friends) inside template instantiations chain onto
/// their namespace-scope entity in either order.
#[test]
fn block_scope_operator_decl_in_instantiation_chained() {
    let (ast, i) = parse(
        "struct A { int v; };\n\
         bool operator==(A a, A b) { return a.v == b.v; }\n\
         template <class T> bool t_eq(T) {\n\
           bool operator==(A, A);\n\
           struct L { friend bool operator==(A, A); };\n\
           A a{1}, b{1};\n\
           return a == b;\n\
         }\n\
         bool use_eq() { return t_eq(1) && t_eq(1L); }\n\
         struct B { int v; };\n\
         template <class T> bool op_after(T a, T b) {\n\
           bool operator==(T, T);\n\
           return a == b;\n\
         }\n\
         template bool op_after<B>(B, B);\n\
         bool operator==(B a, B b) { return a.v == b.v; }\n\
         int operator\"\"_k(unsigned long long x) { return (int)x; }\n\
         template <class T> T lit_before() {\n\
           T operator\"\"_k(unsigned long long);\n\
           return operator\"\"_k(7);\n\
         }\n\
         template int lit_before<int>();\n\
         template <class T> T lit_after() {\n\
           T operator\"\"_m(unsigned long long);\n\
           return operator\"\"_m(8);\n\
         }\n\
         template int lit_after<int>();\n\
         int operator\"\"_m(unsigned long long x) { return (int)x; }\n",
    );

    let ops: Vec<DeclId> = ast
        .decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == DeclKind::Function
                && ast.decls.get(d).name().as_operator()
                    == Some(kiln_ast::names::OverloadedOperator::EqualEqual)
                && ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t))
        })
        .collect();
    let first_op_def = ops
        .iter()
        .copied()
        .find(|&d| ast.decls.function(d).is_some_and(|f| f.body.is_some()))
        .expect("operator==(A, A) def");
    let second_op_def = ops
        .iter()
        .rev()
        .copied()
        .find(|&d| ast.decls.function(d).is_some_and(|f| f.body.is_some()))
        .expect("operator==(B, B) def");
    assert_ne!(first_op_def, second_op_def);
    for &d in &ops {
        let def = ast.definition(d);
        assert!(
            def == Some(first_op_def) || def == Some(second_op_def),
            "operator== decl {d:?} not chained to its definition (first={:?}, def={def:?})",
            ast.first(d),
        );
    }
    assert!(ast.redecls_of(first_op_def).count() >= 5, "operator==(A, A) chain too short");
    assert_eq!(ast.redecls_of(second_op_def).count(), 2, "operator==(B, B) chain");

    for (suffix, expect_cnt) in [("_k", 2usize), ("_m", 2usize)] {
        let lits: Vec<DeclId> = ast
            .decls
            .ids()
            .filter(|&d| {
                ast.decls.get(d).kind() == DeclKind::Function
                    && ast
                        .decls
                        .get(d)
                        .name()
                        .as_literal_operator()
                        .is_some_and(|s| s.as_str(&i) == suffix)
                    && ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t))
            })
            .collect();
        assert_eq!(lits.len(), expect_cnt, "operator\"\"{suffix}: {lits:?}");
        assert_eq!(ast.first(lits[0]), ast.first(lits[1]), "operator\"\"{suffix}");
        assert!(ast.definition(lits[0]).is_some(), "operator\"\"{suffix} def");
        assert!(ast.definition(lits[1]).is_some(), "operator\"\"{suffix} def");
    }
}

/// WP-3936: `[dcl.link]/7` — block-scope `extern` declarations inside
/// `extern "C"` (member functions, lambdas, lambdas inside member functions,
/// generic-lambda instantiations, differing parameter names, in either order)
/// chain with their C-linkage namesake in another namespace, while
/// non-`extern "C"` block-scope declarations and non-`extern` locals stay
/// separate.
#[test]
fn extern_c_block_scope_wp3936() {
    let (ast, i) = parse(
        "namespace a { extern \"C\" int f(double x) { return (int)x; } }\n\
         extern \"C\" {\n\
           struct S {\n\
             void g() { extern int f(double y); f(1.0); }\n\
             int m() {\n\
               auto ml = [] { extern int f(double z); return f(2.0); };\n\
               return ml();\n\
             }\n\
           };\n\
           void outer() {\n\
             auto lam = [] { extern int f(double); return f(3.0); };\n\
             auto glam = [](auto v) { extern int f(decltype(v)); return f(v); };\n\
             lam();\n\
             glam(4.0);\n\
           }\n\
         }\n\
         extern \"C\" {\n\
           void rev_outer() {\n\
             auto lam = [] { extern int rf(double); return rf(1.0); };\n\
             lam();\n\
           }\n\
         }\n\
         namespace a2 { extern \"C\" int rf(double x) { return (int)x; } }\n\
         namespace b { void h() { extern int f(double); f(1.0); } }\n\
         extern \"C\" {\n\
           int ctrl_locals() {\n\
             static int f = 1;\n\
             int rf = 2;\n\
             return f + rf;\n\
           }\n\
         }\n",
    );

    let fs: Vec<DeclId> = all(&ast, &i, DeclKind::Function, "f")
        .into_iter()
        .filter(|&d| ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t)))
        .collect();
    assert_eq!(fs.len(), 6, "f decls: {fs:?}");
    let (a_f, b_f) = (fs[0], fs[5]);
    for &d in &fs[..5] {
        assert_eq!(ast.first(d), ast.first(a_f), "extern C f decl {d:?} not chained to a::f");
        assert_eq!(ast.definition(d), Some(a_f), "extern C f decl {d:?} missing def");
        assert!(ast.is_extern_c(d), "extern C f decl {d:?} should be extern \"C\"");
    }
    assert_eq!(ast.redecls_of(a_f).count(), 5);
    assert_ne!(ast.first(b_f), ast.first(a_f), "control b::h::f must not chain with a::f");
    assert!(!ast.is_extern_c(b_f), "control b::h::f must stay C++ linkage");

    let rfs: Vec<DeclId> = all(&ast, &i, DeclKind::Function, "rf")
        .into_iter()
        .filter(|&d| ast.decls.get(d).ty().is_some_and(|t| !ast.types.is_dependent(t)))
        .collect();
    assert_eq!(rfs.len(), 2, "rf decls: {rfs:?}");
    assert_eq!(ast.first(rfs[0]), ast.first(rfs[1]));
    assert_eq!(ast.definition(rfs[0]), Some(rfs[1]));
    assert!(ast.is_extern_c(rfs[0]) && ast.is_extern_c(rfs[1]));

    for vname in ["f", "rf"] {
        let vs = all(&ast, &i, DeclKind::Var, vname);
        assert_eq!(vs.len(), 1);
        assert!(!ast.is_extern_c(vs[0]));
        assert_eq!(ast.redecls_of(vs[0]).count(), 1);
    }
}

/// WP-3936: member function body, lambda inside `namespace n5`, and member of a
/// class in an unnamed namespace inside `extern "C"` all chain into single
/// C-linkage entities with declarations in other namespaces.
#[test]
fn extern_c_block_scope_namespace_and_unnamed() {
    let (ast, i) = parse(
        "namespace ma { extern \"C\" { struct MS { int m() { extern int cv; return cv; } }; } }\n\
         namespace mb { extern \"C\" int cv = 1; }\n\
         namespace n5 {\n\
           extern \"C\" {\n\
             int run() {\n\
               auto lam = [] { extern int lfn(int); extern int lvar; return lfn(lvar); };\n\
               return lam();\n\
             }\n\
           }\n\
         }\n\
         namespace other {\n\
           extern \"C\" int lvar = 7;\n\
           extern \"C\" int lfn(int x) { return x + 1; }\n\
         }\n\
         extern \"C\" {\n\
           namespace {\n\
             struct US {\n\
               int m() { extern int uv; extern int uf(int); return uf(uv); }\n\
             };\n\
           }\n\
         }\n\
         namespace ub {\n\
           extern \"C\" int uv = 1;\n\
           extern \"C\" int uf(int x) { return x + 2; }\n\
         }\n",
    );

    for vname in ["cv", "lvar", "uv"] {
        let vs = all(&ast, &i, DeclKind::Var, vname);
        assert_eq!(vs.len(), 2, "{vname}: {vs:?}");
        assert_eq!(ast.first(vs[0]), ast.first(vs[1]), "{vname}");
        assert!(ast.is_extern_c(vs[0]) && ast.is_extern_c(vs[1]), "{vname}");
        assert_eq!(ast.redecls_of(vs[0]).count(), 2, "{vname}");
    }
    for fname in ["lfn", "uf"] {
        let fs = all(&ast, &i, DeclKind::Function, fname);
        assert_eq!(fs.len(), 2, "{fname}: {fs:?}");
        assert_eq!(ast.first(fs[0]), ast.first(fs[1]), "{fname}");
        assert_eq!(ast.definition(fs[0]), Some(fs[1]), "{fname}");
        assert!(ast.is_extern_c(fs[0]) && ast.is_extern_c(fs[1]), "{fname}");
        assert_eq!(ast.redecls_of(fs[0]).count(), 2, "{fname}");
    }
}

/// WP-3944: A1 (`__attribute__((internal_linkage))` inside `extern "C"` keeps
/// separate internal-linkage entities per namespace, covered by WP-3921) and A2
/// (`friend void cf(int)` inside `extern "C"` chains into one entity with
/// another namespace's `extern "C" void cf(int) {}`, covered by WP-3922).
#[test]
fn extern_c_wp3944_a1_a2() {
    let (ast, i) = parse(
        "extern \"C\" {\n\
           namespace A { __attribute__((internal_linkage)) void f() {} }\n\
           namespace B { __attribute__((internal_linkage)) void f() {} }\n\
         }\n\
         namespace a { extern \"C\" { struct S { friend void cf(int); }; } }\n\
         namespace b { extern \"C\" void cf(int) {} }\n",
    );
    let fs = all(&ast, &i, DeclKind::Function, "f");
    assert_eq!(fs.len(), 2);
    assert_ne!(ast.first(fs[0]), ast.first(fs[1]));
    assert!(!ast.is_extern_c(fs[0]) && !ast.is_extern_c(fs[1]));
    assert_eq!(ast.redecls_of(fs[0]).count(), 1);
    assert_eq!(ast.redecls_of(fs[1]).count(), 1);

    let cfs = all(&ast, &i, DeclKind::Function, "cf");
    assert_eq!(cfs.len(), 2);
    assert_eq!(ast.first(cfs[0]), ast.first(cfs[1]));
    assert_eq!(ast.definition(cfs[0]), Some(cfs[1]));
    assert!(ast.is_extern_c(cfs[0]) && ast.is_extern_c(cfs[1]));
    assert_eq!(ast.redecls_of(cfs[0]).count(), 2);
}

/// WP-4731: `Ast::language_linkage_record` exposes verbatim language linkage,
/// innermost lexical `LinkageSpec` (braced vs braceless), and whether every
/// redeclaration in the chain individually carries C language linkage
/// (`[dcl.link]/4, /6-7`).
#[test]
fn language_linkage_record_verbatim_wp4731() {
    let (ast, i) = parse(
        "namespace legacy {\n\
           extern \"C\" int c_hook();\n\
           extern \"C\" { extern int c_var; }\n\
           extern \"C\" int c_mixed(int);\n\
           int c_mixed(int x) { return x; }\n\
         }\n\
         extern \"C\" int c_hook() { return 0; }\n\
         extern \"C\" { int c_var = 1; }\n\
         extern \"C\" { extern \"C++\" { int inner_cxx(int x) { return x; } } }\n\
         extern \"C\" { struct S { int mem(int x) { return x; } }; }\n\
         extern \"C\" { static int c_static = 1; const int c_const = 2; }\n\
         namespace { int anon_var = 3; extern \"C\" { const int anon_const = 4; } }\n\
         extern \"C\" { extern \"C++\" {\n\
           template<class T> T tpl_fn(T x) { return x; }\n\
           template<> int tpl_fn<int>(int x) { return x; }\n\
         } }\n",
    );

    let hooks = all(&ast, &i, DeclKind::Function, "c_hook");
    assert_eq!(hooks.len(), 2);
    for &d in &hooks {
        let rec: LanguageLinkageRecord = ast.language_linkage_record(d);
        assert_eq!(rec.linkage, LanguageLinkage::C);
        assert_eq!(rec.lexical_spec, Some(LinkageLang::C));
        assert!(rec.linkage_spec.is_some());
        assert!(rec.braceless);
        assert!(rec.all_redecls_c_linkage);
    }

    let vars = all(&ast, &i, DeclKind::Var, "c_var");
    assert_eq!(vars.len(), 2);
    for &d in &vars {
        let rec = ast.language_linkage_record(d);
        assert_eq!(rec.linkage, LanguageLinkage::C);
        assert_eq!(rec.lexical_spec, Some(LinkageLang::C));
        assert!(rec.linkage_spec.is_some());
        assert!(!rec.braceless);
        assert!(rec.all_redecls_c_linkage);
    }

    // Redeclaration chain where the second declaration omits `extern "C"`:
    // entity has C linkage, but `all_redecls_c_linkage` is false for both.
    let mixed = all(&ast, &i, DeclKind::Function, "c_mixed");
    assert_eq!(mixed.len(), 2);
    let r0 = ast.language_linkage_record(mixed[0]);
    let r1 = ast.language_linkage_record(mixed[1]);
    assert_eq!(r0.linkage, LanguageLinkage::C);
    assert_eq!(r0.lexical_spec, Some(LinkageLang::C));
    assert!(!r0.all_redecls_c_linkage);
    assert_eq!(r1.linkage, LanguageLinkage::C);
    assert_eq!(r1.lexical_spec, None);
    assert_eq!(r1.linkage_spec, None);
    assert!(!r1.all_redecls_c_linkage);

    // Inner `extern "C++"` block inside `extern "C"`.
    let inner = all(&ast, &i, DeclKind::Function, "inner_cxx")[0];
    let rec = ast.language_linkage_record(inner);
    assert_eq!(rec.linkage, LanguageLinkage::Cxx);
    assert_eq!(rec.lexical_spec, Some(LinkageLang::Cxx));
    assert!(rec.linkage_spec.is_some());
    assert!(!rec.braceless);
    assert!(!rec.all_redecls_c_linkage);

    // Class member inside `extern "C"` has C++ language linkage ([dcl.link]/4).
    let mem = all(&ast, &i, DeclKind::CXXMethod, "mem")[0];
    let rec = ast.language_linkage_record(mem);
    assert_eq!(rec.linkage, LanguageLinkage::Cxx);
    assert_eq!(rec.lexical_spec, Some(LinkageLang::C));
    assert!(!rec.all_redecls_c_linkage);

    // Internal-linkage variables: `static`, braced `const`, plain unnamed-namespace.
    for vname in ["c_static", "c_const", "anon_var", "anon_const"] {
        let v = all(&ast, &i, DeclKind::Var, vname)[0];
        let rec = ast.language_linkage_record(v);
        assert_eq!(rec.linkage, LanguageLinkage::None, "{vname}");
        assert!(!rec.all_redecls_c_linkage, "{vname}");
    }

    // Template pattern and explicit specialization inside `extern "C" { extern "C++" { ... } }`
    // reach the template/specialization exclusions in `decl_has_own_c_language_linkage`
    // and never carry C language linkage ([dcl.link]/4).
    let tpl_fns = all(&ast, &i, DeclKind::Function, "tpl_fn");
    let tpl_pattern =
        tpl_fns.iter().copied().find(|&d| ast.described_template(d).is_some()).unwrap();
    let tpl_spec = tpl_fns.iter().copied().find(|&d| ast.spec_info(d).is_some()).unwrap();
    for (label, d) in [("pattern", tpl_pattern), ("explicit-spec", tpl_spec)] {
        assert!(!ast.decl_has_own_c_language_linkage(d), "{label}");
        let rec = ast.language_linkage_record(d);
        assert_eq!(rec.linkage, LanguageLinkage::Cxx, "{label}");
        assert_eq!(rec.lexical_spec, Some(LinkageLang::Cxx), "{label}");
        assert!(!rec.all_redecls_c_linkage, "{label}");
    }
}
