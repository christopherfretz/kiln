//! Semantic queries on the finished unit for tooling clients (spec/ast.md
//! §29; WP-3851): `Ast::is_var_definition` ([basic.def]/2),
//! `kiln_ast::assoc::associated_entities` ([basic.lookup.argdep]/3) and
//! `kiln_ast::visibility::visibility` (clang `getLVForDecl`). Each test
//! parses a TU, drops sema, and asks the `Ast` alone. The sources are
//! taken from the corpus tests of each rule (named per test).

use std::sync::Arc;

use kiln_ast::assoc::{AssocSet, associated_entities};
use kiln_ast::decl::DeclKind;
use kiln_ast::types::ArgView;
use kiln_ast::visibility::{Visibility, VisibilityOptions, visibility};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_parse::{ParseOptions, parse_file};
use kiln_sema::target::{Arch, Target};
use kiln_source::SourceManager;
use kiln_source::symbol::Interner;

struct Unit {
    ast: Ast,
    i: Arc<Interner>,
}

/// The `Ast` of `src` (which must compile cleanly) under `opts`.
fn parse_with(src: &str, name: &str, opts: &ParseOptions) -> Unit {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual(name, src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, &i, file, &engine, target, opts);
    let diags: Vec<String> = sink.take().iter().map(|d| d.message.clone()).collect();
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    drop(engine);
    Unit { ast, i }
}

fn parse(src: &str) -> Unit {
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    parse_with(src, "t.cpp", &opts)
}

impl Unit {
    /// The simple name of `d`.
    fn name(&self, d: DeclId) -> String {
        self.ast.names.simple_spelling(self.ast.decls.get(d).name(), &self.i).unwrap_or_default()
    }

    /// Every declaration named `n` satisfying `kind`, in creation order.
    fn all(&self, n: &str, kind: impl Fn(DeclKind) -> bool) -> Vec<DeclId> {
        self.ast
            .decls
            .ids()
            .filter(|&d| kind(self.ast.decls.get(d).kind()) && self.name(d) == n)
            .collect()
    }

    /// The variable declarations named `n`, in creation order.
    fn vars(&self, n: &str) -> Vec<DeclId> {
        self.all(n, |k| matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization))
    }

    /// The only declaration of kind `kind` named `n`.
    fn one(&self, kind: DeclKind, n: &str) -> DeclId {
        let v = self.all(n, |k| k == kind);
        assert_eq!(v.len(), 1, "{kind:?} {n}: {v:?}");
        v[0]
    }

    /// The function named `n` that is a definition (a body).
    fn fn_def(&self, n: &str) -> DeclId {
        let v: Vec<DeclId> = self
            .all(n, DeclKind::is_function)
            .into_iter()
            .filter(|&d| self.ast.decls.function(d).is_some_and(|f| f.body.is_some()))
            .collect();
        assert_eq!(v.len(), 1, "definition of {n}: {v:?}");
        v[0]
    }

    /// The specialization named `n` whose first template argument is the
    /// type named `arg` (through pointers).
    fn spec_of(&self, n: &str, arg: &str, kind: impl Fn(DeclKind) -> bool) -> DeclId {
        let v: Vec<DeclId> = self
            .all(n, kind)
            .into_iter()
            .filter(|&d| {
                self.ast.spec_info(self.ast.first(d)).is_some_and(|(_, s)| {
                    self.ast.types.args(s.args).first().is_some_and(|a| match a.view() {
                        ArgView::Type(t) => self.type_names(t) == arg,
                        _ => false,
                    })
                })
            })
            .collect();
        assert!(!v.is_empty(), "{n}<{arg}>");
        v[0]
    }

    /// The name of the class or enumeration `t` names, through pointers.
    fn type_names(&self, t: QualType) -> String {
        let types = &self.ast.types;
        let t = types.pointee(t).unwrap_or(t);
        types.as_record(t).or_else(|| types.as_enum(t)).map(|d| self.name(d)).unwrap_or_default()
    }

    /// The declared type of variable `n`.
    fn var_type(&self, n: &str) -> QualType {
        let v = self.vars(n);
        self.ast.decls.get(v[0]).ty().expect("a variable has a type")
    }

    /// The names of `ds`, sorted.
    fn names(&self, ds: &[DeclId]) -> Vec<String> {
        let mut v: Vec<String> = ds.iter().map(|&d| self.name(d)).collect();
        v.sort();
        v
    }

    /// The names of the associated set of variable `n`'s type, as
    /// (namespaces, classes, enumerations); the global namespace is `::`.
    fn assoc_of(&self, n: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        let s: AssocSet = associated_entities(&self.ast, self.var_type(n));
        let mut ns: Vec<String> = s
            .namespaces
            .iter()
            .map(|&d| {
                if self.ast.decls.get(d).kind() == DeclKind::TranslationUnit {
                    "::".to_owned()
                } else {
                    self.name(d)
                }
            })
            .collect();
        ns.sort();
        (ns, self.names(&s.classes), self.names(&s.enums))
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// [basic.def]/2 (tests/conformance/depr.static.constexpr,
/// class.static.data, temp.expl.spec, dcl.link, ext.gnu.selectany): which
/// variable declarations are definitions.
#[test]
fn var_definition_basic_def() {
    let u = parse(
        "extern int a;\n\
         extern const int b = 1;\n\
         int c;\n\
         static int d;\n\
         struct S {\n\
           static int m;\n\
           static inline int i = 1;\n\
           static constexpr int k = 2;\n\
           static const int ci = 3;\n\
         };\n\
         int S::m = 0;\n\
         constexpr int S::k;\n\
         const int S::ci;\n\
         extern \"C\" int e;\n\
         extern \"C\" { int f; }\n\
         template <class T> struct C { static int n; };\n\
         template <> int C<char>::n;\n\
         template <> int C<int>::n = 1;\n\
         __attribute__((selectany)) extern int sa;\n\
         extern int sa;\n\
         void g() { int loc; extern int a; static int sl; }\n",
    );
    let ast = &u.ast;
    let def = |n: &str| -> Vec<bool> {
        u.vars(n).into_iter().map(|v| ast.is_var_definition(v)).collect()
    };
    // /2.2: `extern` without an initializer declares; with one, defines.
    // The block-scope `extern int a;` declares too.
    assert_eq!(def("a"), [false, false]);
    assert_eq!(def("b"), [true]);
    assert_eq!(def("c"), [true]);
    assert_eq!(def("d"), [true]);
    // /2.4: a static data member in its class declares unless inline
    // (constexpr implies inline); the out-of-class one defines.
    assert_eq!(def("m"), [false, true]);
    assert_eq!(def("i"), [true]);
    assert_eq!(def("ci"), [false, true]);
    // /2.5, [depr.static.constexpr]: the redundant redeclaration declares.
    assert_eq!(def("k"), [true, false]);
    assert!(ast.redundant_constexpr_member_redecl(u.vars("k")[1]));
    assert!(ast.is_in_class_static(u.vars("k")[0]));
    // [dcl.link]/8: braceless `extern "C"` is `extern`.
    assert_eq!(def("e"), [false]);
    assert_eq!(def("f"), [true]);
    // [temp.expl.spec]/14: an explicit specialization of a static data
    // member without an initializer declares.
    let at_tu = |v: DeclId| {
        ast.decls
            .lexical_ctx(v)
            .is_some_and(|l| ast.decls.get(l).kind() == DeclKind::TranslationUnit)
    };
    let n: Vec<bool> =
        u.vars("n").into_iter().filter(|&v| at_tu(v)).map(|v| ast.is_var_definition(v)).collect();
    assert_eq!(n, [false, true]);
    // GNU `selectany` on the declaration itself makes `extern` a
    // definition; inherited by a later redeclaration, it does not.
    assert_eq!(def("sa"), [true, false]);
    // A local variable and a static local are definitions.
    assert_eq!(def("loc"), [true]);
    assert_eq!(def("sl"), [true]);
    assert!(ast.is_static_local(u.vars("sl")[0]));
    assert!(!ast.is_static_local(u.vars("loc")[0]));
    // Not a variable.
    assert!(!ast.is_var_definition(u.fn_def("g")));
}

/// [temp.expl.spec]/14 (WP-3892): explicit specializations of static data
/// member templates without an initializer are declarations, not definitions,
/// whether before or after the defining specialization.
#[test]
fn var_definition_static_member_template_explicit_spec() {
    let u = parse(
        "struct S1 { template <class T> static inline int m = 1; };\n\
         template <> inline int S1::m<int> = 9;\n\
         template <> int S1::m<int>;\n\
         struct S2 { template <class T> static inline int m2 = 1; };\n\
         template <> int S2::m2<int>;\n\
         template <> inline int S2::m2<int> = 9;\n\
         struct S3 { template <class T> static inline int m3 = 1; };\n\
         template <> int S3::m3<int>;\n",
    );
    let ast = &u.ast;
    let spec_defs = |n: &str| -> Vec<bool> {
        u.vars(n)
            .into_iter()
            .filter(|&v| ast.spec_info(v).is_some())
            .map(|v| ast.is_var_definition(v))
            .collect()
    };
    assert_eq!(spec_defs("m"), [true, false]);
    assert_eq!(spec_defs("m2"), [false, true]);
    assert_eq!(spec_defs("m3"), [false]);
}

/// C [6.9.2]/2: a file-scope declaration without an initializer and
/// without `extern` is a (tentative) definition.
#[test]
fn var_definition_c_tentative() {
    let opts = ParseOptions { c: Some(kiln_lex::CStd::C17), ..ParseOptions::default() };
    let u = parse_with("int t;\nint t;\nextern int x;\nint y = 1;\n", "t.c", &opts);
    let def = |n: &str| -> Vec<bool> {
        u.vars(n).into_iter().map(|v| u.ast.is_var_definition(v)).collect()
    };
    assert_eq!(def("t"), [true, true]);
    assert_eq!(def("x"), [false]);
    assert_eq!(def("y"), [true]);
}

/// [basic.lookup.argdep]/3 (tests/conformance/basic.lookup.argdep/adl.cpp,
/// base-template-args-not-associated.cpp): classes, their bases and
/// enclosing classes, a specialization's own template arguments (not a
/// base's or the enclosing class's), enumerations, compound types.
#[test]
fn associated_entities_basic_lookup_argdep() {
    let u = parse(
        "namespace N {\n\
         struct A {};\n\
         struct B : A {};\n\
         enum E { e0 };\n\
         template <class T> struct W {};\n\
         struct O { enum class In { x }; };\n\
         }\n\
         namespace adl { struct A {}; }\n\
         namespace lib {\n\
         template <class T> struct B {};\n\
         struct E : B<adl::A> {};\n\
         template <class T> struct F : B<T> {};\n\
         template <class T> struct V { struct It : B<T> {}; };\n\
         }\n\
         namespace Q { inline namespace v1 { struct X {}; } }\n\
         N::A a; N::B b; N::E e; N::W<N::A> *w; N::O::In in;\n\
         lib::E le; lib::F<adl::A> lf; lib::V<adl::A>::It it;\n\
         void (*fp)(N::A, Q::X); int N::A::*mp; int i;\n",
    );
    let (ns, cls, en) = u.assoc_of("a");
    assert_eq!((ns, cls, en), (strs(&["N"]), strs(&["A"]), vec![]));
    assert_eq!(u.assoc_of("b").1, strs(&["A", "B"]));
    assert_eq!(u.assoc_of("e"), (strs(&["N"]), vec![], strs(&["E"])));
    // /3.2: a specialization's template arguments.
    assert_eq!(u.assoc_of("w").1, strs(&["A", "W"]));
    // /3.3: an enumeration's class.
    assert_eq!(u.assoc_of("in"), (strs(&["N"]), strs(&["O"]), strs(&["In"])));
    // A base's template arguments are not associated: no `adl`.
    let (ns, cls, _) = u.assoc_of("le");
    assert_eq!((ns, cls), (strs(&["lib"]), strs(&["B", "E"])));
    // The class's own are.
    assert_eq!(u.assoc_of("lf").0, strs(&["adl", "lib"]));
    // A nested class: the enclosing class, not its arguments.
    let (ns, cls, _) = u.assoc_of("it");
    assert_eq!((ns, cls), (strs(&["lib"]), strs(&["B", "It", "V"])));
    // Function types and member pointers; an inline namespace adds its
    // enclosing namespace.
    assert_eq!(u.assoc_of("fp"), (strs(&["N", "Q", "v1"]), strs(&["A", "X"]), vec![]));
    assert_eq!(u.assoc_of("mp").1, strs(&["A"]));
    assert_eq!(u.assoc_of("i"), (vec![], vec![], vec![]));
}

/// What the finished unit cannot answer (spec/ast.md §29.2): an associated
/// class template specialization never instantiated (named only through a
/// pointer) has no bases, where sema's lookup would instantiate it first.
#[test]
fn associated_entities_uninstantiated_specialization() {
    let u = parse(
        "namespace b { struct Tag {}; template <class T> struct Base {}; }\n\
         namespace d { template <class T> struct D : b::Base<T> {}; }\n\
         d::D<int> *p;\n\
         d::D<long> q;\n",
    );
    assert_eq!(u.assoc_of("p").1, strs(&["D"]));
    assert_eq!(u.assoc_of("q").1, strs(&["Base", "D"]));
    assert_eq!(u.assoc_of("q").0, strs(&["b", "d"]));
}

/// [basic.lookup.argdep]/3.1 (P2996R13; tests/conformance/
/// basic.lookup.argdep/p3-meta-info-std-meta.cpp): `std::meta::info`
/// associates `std::meta` and `std::meta::operators`.
#[test]
fn associated_entities_meta_info() {
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let u = parse_with(
        "namespace std { inline namespace __1 { namespace meta { enum class operators {}; } } }\n\
         constexpr auto r = ^^int;\n\
         const decltype(^^int) *pr = nullptr;\n",
        "t.cpp",
        &opts,
    );
    for v in ["r", "pr"] {
        let (ns, cls, en) = u.assoc_of(v);
        assert_eq!(ns, strs(&["meta"]), "{v}");
        assert!(cls.is_empty());
        assert_eq!(en, strs(&["operators"]), "{v}");
    }
}

fn opts(value: Visibility, inlines_hidden: bool) -> VisibilityOptions {
    VisibilityOptions { value, ty: value, inlines_hidden, ..VisibilityOptions::default() }
}

/// clang `getLVForDecl` (`tests/codegen/visibility_hidden_tu.cpp`,
/// `visibility_class_attr.cpp`): the default and `-fvisibility=hidden`,
/// an attribute on the class against one on the member, and an anonymous
/// namespace (internal linkage: default).
#[test]
fn visibility_default_hidden_class_member() {
    let u = parse(
        "struct __attribute__((visibility(\"default\"))) Exported {\n\
           virtual ~Exported();\n\
           int get() const;\n\
           static int count;\n\
         };\n\
         int Exported::get() const { return 0; }\n\
         int Exported::count = 0;\n\
         struct Internal { int get() const; };\n\
         int Internal::get() const { return 2; }\n\
         __attribute__((visibility(\"default\"))) int api(int a) { return a + 1; }\n\
         int helper(int a) { return a * 2; }\n\
         struct __attribute__((visibility(\"hidden\"))) Base {\n\
           int f();\n\
           __attribute__((visibility(\"default\"))) int exported();\n\
           static int s;\n\
         };\n\
         int Base::f() { return 1; }\n\
         int Base::exported() { return 2; }\n\
         int Base::s = 3;\n\
         struct __attribute__((visibility(\"protected\"))) P { void p(); };\n\
         void P::p() {}\n\
         namespace { int anon_fn() { return 1; } struct AnonC {}; }\n\
         namespace __attribute__((visibility(\"hidden\"))) hns { int in_ns() { return 0; } }\n\
         int use() { return anon_fn(); }\n",
    );
    let ast = &u.ast;
    let def = VisibilityOptions::default();
    let hidden = opts(Visibility::Hidden, false);
    let vis = |d: DeclId, o: &VisibilityOptions| visibility(ast, d, o);
    let helper = u.fn_def("helper");
    // Default: everything default but the attributes.
    assert_eq!(vis(helper, &def), Visibility::Default);
    assert_eq!(vis(u.fn_def("f"), &def), Visibility::Hidden);
    assert_eq!(vis(u.one(DeclKind::CXXRecord, "Base"), &def), Visibility::Hidden);
    assert_eq!(vis(u.fn_def("p"), &def), Visibility::Protected);
    assert_eq!(vis(u.fn_def("in_ns"), &def), Visibility::Hidden);
    // -fvisibility=hidden.
    assert_eq!(vis(helper, &hidden), Visibility::Hidden);
    assert_eq!(vis(u.fn_def("api"), &hidden), Visibility::Default);
    assert_eq!(vis(u.one(DeclKind::CXXRecord, "Internal"), &hidden), Visibility::Hidden);
    assert_eq!(vis(u.one(DeclKind::CXXRecord, "Exported"), &hidden), Visibility::Default);
    let gets = u.all("get", |k| k == DeclKind::CXXMethod);
    let get_of = |class: &str| {
        gets.iter()
            .copied()
            .find(|&g| {
                ast.decls.function(g).is_some_and(|f| f.body.is_some())
                    && u.name(ast.decls.get(g).ctx().expect("class")) == class
            })
            .expect("get")
    };
    assert_eq!(vis(get_of("Exported"), &hidden), Visibility::Default);
    assert_eq!(vis(get_of("Internal"), &hidden), Visibility::Hidden);
    assert_eq!(vis(u.vars("count")[1], &hidden), Visibility::Default);
    // A member's own attribute beats its class's.
    assert_eq!(vis(u.fn_def("exported"), &def), Visibility::Default);
    assert_eq!(vis(u.vars("s")[1], &def), Visibility::Hidden);
    // An anonymous namespace: internal linkage, default visibility.
    assert_eq!(vis(u.fn_def("anon_fn"), &hidden), Visibility::Default);
    assert_eq!(vis(u.one(DeclKind::CXXRecord, "AnonC"), &hidden), Visibility::Default);
    // -fvisibility-ms-compat: values hidden, types default.
    let ms = VisibilityOptions { value: Visibility::Hidden, ..VisibilityOptions::default() };
    assert_eq!(vis(helper, &ms), Visibility::Hidden);
    assert_eq!(vis(u.one(DeclKind::CXXRecord, "Internal"), &ms), Visibility::Default);
}

/// clang `mergeTemplateLV` (`tests/codegen/visibility_templates.cpp`): a
/// hidden template argument makes the specialization hidden, unless the
/// explicit instantiation has its own attribute.
#[test]
fn visibility_template_arguments() {
    let u = parse(
        "struct __attribute__((visibility(\"hidden\"))) H {};\n\
         struct D {};\n\
         template <class T> void tf() {}\n\
         template void tf<H>();\n\
         template void tf<D>();\n\
         template <class T> struct TP { virtual void v() {} };\n\
         template struct TP<H *>;\n\
         template struct TP<D>;\n\
         template <class T> struct TX {};\n\
         template struct __attribute__((visibility(\"default\"))) TX<H>;\n",
    );
    let ast = &u.ast;
    let def = VisibilityOptions::default();
    let vis = |d: DeclId| visibility(ast, d, &def);
    let is_fn = |k: DeclKind| k.is_function();
    let is_cls =
        |k: DeclKind| matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization);
    assert_eq!(vis(u.spec_of("tf", "H", is_fn)), Visibility::Hidden);
    assert_eq!(vis(u.spec_of("tf", "D", is_fn)), Visibility::Default);
    assert_eq!(vis(u.spec_of("TP", "H", is_cls)), Visibility::Hidden);
    assert_eq!(vis(u.spec_of("TP", "D", is_cls)), Visibility::Default);
    assert_eq!(vis(u.spec_of("TX", "H", is_cls)), Visibility::Default);
}

/// clang `useInlineVisibilityHidden` (tests/codegen/
/// `visibility_inlines_hidden.cpp`): `-fvisibility-inlines-hidden` hides an
/// inline function without an attribute, not an out-of-line member, nor
/// one with an attribute, nor an explicit instantiation.
#[test]
fn visibility_inlines_hidden() {
    let u = parse(
        "struct S {\n\
           int inl() { return 1; }\n\
           int outl();\n\
           inline int later();\n\
           __attribute__((visibility(\"default\"))) int kept() { return 4; }\n\
         };\n\
         int S::outl() { return 2; }\n\
         int S::later() { return 3; }\n\
         inline int free_inline() { return 5; }\n\
         template <class T> struct TS { T m() { return T(); } };\n\
         template struct TS<long>;\n\
         int use() { return free_inline(); }\n",
    );
    let ast = &u.ast;
    let ih = opts(Visibility::Default, true);
    let vis = |n: &str, o: &VisibilityOptions| visibility(ast, u.fn_def(n), o);
    assert_eq!(vis("inl", &ih), Visibility::Hidden);
    assert_eq!(vis("later", &ih), Visibility::Hidden);
    assert_eq!(vis("free_inline", &ih), Visibility::Hidden);
    assert_eq!(vis("outl", &ih), Visibility::Default);
    assert_eq!(vis("kept", &ih), Visibility::Default);
    let ms: Vec<DeclId> = u
        .all("m", |k| k == DeclKind::CXXMethod)
        .into_iter()
        .filter(|&d| ast.spec_info(ast.decls.get(d).ctx().expect("class")).is_some())
        .collect();
    assert!(!ms.is_empty());
    for d in ms {
        assert_eq!(visibility(ast, d, &ih), Visibility::Default, "explicit instantiation");
    }
    // Without the flag, nothing is hidden.
    assert_eq!(vis("inl", &VisibilityOptions::default()), Visibility::Default);
}

/// WP-3924 (`Ast::enclosing_namespace`): climbs classes, functions,
/// `LinkageSpec`, and `Export` to the innermost enclosing namespace (with
/// `primary_context` applied so reopened namespaces return their first
/// declaration; `TranslationUnit` counts as the global namespace). Inline
/// namespaces are not skipped (an inline namespace returns itself).
///
/// For friends, `enclosing_namespace` follows semantic contexts
/// (`DeclNode::ctx`): the `DeclKind::Friend` node lives in the befriending
/// class and returns the class's enclosing namespace, whereas the befriended
/// declaration returns its own semantic enclosing namespace (the befriending
/// class's namespace for an unqualified hidden friend; the nominated namespace
/// for a qualified cross-namespace friend).
#[test]
fn enclosing_namespace_queries() {
    let u = parse(
        "int tu_var;\n\
         void tu_fn() { struct TuLocal { int x; }; }\n\
         extern \"C\" { int tu_ext_c; }\n\
         namespace N {\n\
           void f() {\n\
             int local_v = 0;\n\
             struct Local { int lx; void lm() {} };\n\
             (void)local_v;\n\
           }\n\
           struct Outer { struct Inner { int ix; void im(); }; };\n\
           extern \"C\" { int ext_c_in_n; }\n\
           inline namespace I { int in_i; }\n\
           struct Befriender { friend void hidden_friend(); };\n\
         }\n\
         namespace N {\n\
           int in_reopened_n;\n\
           inline namespace I { int in_reopened_i; }\n\
         }\n\
         extern \"C\" { namespace M { void qf(); } }\n\
         namespace P { struct Q { friend void M::qf(); }; }\n",
    );
    let ast = &u.ast;
    let ns_n = u.all("N", |k| k == DeclKind::Namespace);
    assert_eq!(ns_n.len(), 2);
    let n_first = ns_n[0];
    let n_second = ns_n[1];
    let ns_i = u.all("I", |k| k == DeclKind::Namespace);
    assert_eq!(ns_i.len(), 2);
    let i_first = ns_i[0];
    let i_second = ns_i[1];
    let m_ns = u.one(DeclKind::Namespace, "M");
    let p_ns = u.one(DeclKind::Namespace, "P");

    // TranslationUnit and TU-scope declarations (including local class and extern "C").
    assert_eq!(ast.enclosing_namespace(ast.tu), ast.tu);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "tu_var")), ast.tu);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::CXXRecord, "TuLocal")), ast.tu);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "tu_ext_c")), ast.tu);

    // Local class (and its members and local var) in a function inside a namespace.
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "local_v")), n_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::CXXRecord, "Local")), n_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Field, "lx")), n_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::CXXMethod, "lm")), n_first);

    // Nested-class members and reopened namespace canonicalization (`primary_context`).
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Field, "ix")), n_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::CXXMethod, "im")), n_first);
    assert_eq!(ast.enclosing_namespace(n_first), n_first);
    assert_eq!(ast.enclosing_namespace(n_second), n_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "in_reopened_n")), n_first);

    // `extern "C" {}` in a namespace and namespace inside `extern "C" {}`.
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "ext_c_in_n")), n_first);
    assert_eq!(ast.enclosing_namespace(m_ns), m_ns);

    // Inline namespace returns itself (canonicalized across reopenings), and members inside it
    // return the inline namespace rather than skipping to `N`.
    assert_eq!(ast.enclosing_namespace(i_first), i_first);
    assert_eq!(ast.enclosing_namespace(i_second), i_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "in_i")), i_first);
    assert_eq!(ast.enclosing_namespace(u.one(DeclKind::Var, "in_reopened_i")), i_first);

    // Friends:
    // 1. Unqualified hidden friend in `N::Befriender`: both the `Friend` node (in `Befriender`)
    //    and the `Function` declaration (semantic context `N`) return `N`.
    let hf = u.one(DeclKind::Function, "hidden_friend");
    assert_eq!(ast.enclosing_namespace(hf), n_first);
    let hf_friend = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Friend
                && ast.decls.friend_target(d) == kiln_ast::decl::FriendTarget::Decl(hf)
        })
        .expect("Friend node for hidden_friend");
    assert_eq!(ast.enclosing_namespace(hf_friend), n_first);

    // 2. Qualified cross-namespace friend `friend void M::qf();` in `P::Q`:
    //    the `Friend` node lives in `P::Q` so its enclosing namespace is `P`,
    //    while the friend-redeclared `Function` semantically belongs to `M`.
    let qfs = u.all("qf", |k| k == DeclKind::Function);
    assert_eq!(qfs.len(), 2);
    let qf_friend_fn = qfs[1];
    assert_eq!(ast.enclosing_namespace(qf_friend_fn), m_ns);
    let qf_friend_node = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Friend
                && ast.decls.friend_target(d) == kiln_ast::decl::FriendTarget::Decl(qf_friend_fn)
        })
        .expect("Friend node for M::qf");
    assert_eq!(ast.enclosing_namespace(qf_friend_node), p_ns);

    // `export` in a module (at TU scope, inside a namespace, and `export namespace`).
    let mu = parse(
        "export module m;\n\
         export int exported_tu;\n\
         export { int exported_block_tu; }\n\
         namespace N { export { int exported_in_n; } }\n\
         export namespace E { int in_exported_ns; }\n",
    );
    let mast = &mu.ast;
    let mn = mu.one(DeclKind::Namespace, "N");
    let me = mu.one(DeclKind::Namespace, "E");
    assert_eq!(mast.enclosing_namespace(mu.one(DeclKind::Var, "exported_tu")), mast.tu);
    assert_eq!(mast.enclosing_namespace(mu.one(DeclKind::Var, "exported_block_tu")), mast.tu);
    assert_eq!(mast.enclosing_namespace(mu.one(DeclKind::Var, "exported_in_n")), mn);
    assert_eq!(mast.enclosing_namespace(mu.one(DeclKind::Var, "in_exported_ns")), me);
}

/// WP-3924 / WP-3945: `Ast::enclosing_namespace` for a block-scope local class
/// and a block-scope `extern` variable inside a member function of a class in
/// namespace `a`, plus a global declaration returning `ast.tu`.
#[test]
fn enclosing_namespace_block_scope_local_and_extern() {
    let bu = parse(
        "int global_x;\n\
         namespace a {\n\
           struct S {\n\
             void m() {\n\
               struct Local {};\n\
               extern int bx;\n\
               (void)sizeof(Local);\n\
               (void)bx;\n\
             }\n\
           };\n\
         }\n",
    );
    let ba = bu.one(DeclKind::Namespace, "a");
    assert_eq!(bu.ast.enclosing_namespace(bu.one(DeclKind::CXXRecord, "Local")), ba);
    assert_eq!(bu.ast.enclosing_namespace(bu.one(DeclKind::Var, "bx")), ba);
    assert_eq!(bu.ast.enclosing_namespace(bu.one(DeclKind::Var, "global_x")), bu.ast.tu);
}
