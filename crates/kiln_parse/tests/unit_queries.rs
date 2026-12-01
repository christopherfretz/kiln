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

/// WP-3899: `Ast::linkage` on specializations with TU-local template arguments
/// takes the weaker of the template's linkage and its template arguments'
/// linkages (recursively through compound types, packs, nested specializations,
/// template template arguments, lambdas/local classes, and pointer/class
/// NTTPs), and `Ast::is_tu_local` implements `[basic.link]/14-15`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "single TU exercising all template-argument linkage forms together"
)]
fn linkage_specialization_tu_local_args() {
    use kiln_ast::linkage::Linkage;
    let u = parse(
        "namespace {\n\
           struct X { int mem() { return 1; } };\n\
           template <class T> struct TT {};\n\
           auto anon_lam = [](){};\n\
           int anon_var = 5;\n\
           struct AnonHolder { int v; };\n\
         }\n\
         static int static_obj = 1;\n\
         static int static_fn() { return 1; }\n\
         static auto static_lam = [](){};\n\
         auto plain_global_lam = [](){};\n\
         inline auto inline_global_lam = [](){};\n\
         struct Ext { int mem() { return 2; } };\n\
         template <class T> struct ExtTT {};\n\
         int ext_obj = 2;\n\
         int ext_fn() { return 2; }\n\
         namespace legacy {\n\
           template <class T> int f(T);\n\
           template <> int f<X>(X) { return 1; }\n\
           template <> int f<Ext>(Ext) { return 2; }\n\
           template <class T> int g(T) { return 3; }\n\
           template <class T> int gt() { return 4; }\n\
           template <class T> struct C { static int sv; int m(); };\n\
           template <class T> int C<T>::sv = 1;\n\
           template <class T> int C<T>::m() { return 1; }\n\
           template <> struct C<X> { static int sv; int m(); };\n\
           int C<X>::sv = 2;\n\
           int C<X>::m() { return 2; }\n\
           template <> struct C<Ext> { static int sv; int m(); };\n\
           int C<Ext>::sv = 3;\n\
           int C<Ext>::m() { return 3; }\n\
           template <class T, class U> struct PS { static int k; };\n\
           template <class T> struct PS<T*, X> { static int k; };\n\
           template <class T> struct PS<T*, Ext> { static int k; };\n\
           template <class T> int PS<T*, X>::k = 1;\n\
           template <class T> int PS<T*, Ext>::k = 2;\n\
           template <class T> int vt = 10;\n\
           template <> int vt<X> = 20;\n\
           template <> int vt<Ext> = 30;\n\
           template <class T> int vt_inst = 40;\n\
           template <class T, class U> int vp = 1;\n\
           template <class T> int vp<T*, X> = 2;\n\
           template <class T> int vp<T*, Ext> = 3;\n\
           template <class T> struct TS { T t; };\n\
           template <class... Ts> int pack_f(Ts...) { return sizeof...(Ts); }\n\
           template <template <class> class T> int tt_f() { return 1; }\n\
           template <int* P> int nttp_ptr() { return *P; }\n\
           template <int& R> int nttp_ref() { return R; }\n\
           template <int (*F)()> int nttp_fn() { return F(); }\n\
           struct Holder { int* p; };\n\
           template <Holder H> int class_nttp_f() { return *H.p; }\n\
           template <AnonHolder H> int anon_class_nttp_f() { return H.v; }\n\
         }\n\
         void non_inline_fn() {\n\
           struct Local {};\n\
           auto block_lam = [](){};\n\
           (void)legacy::g(Local{});\n\
           (void)legacy::g(block_lam);\n\
         }\n\
         inline void inline_fn() {\n\
           struct InlLocal {};\n\
           auto inl_lam = [](){};\n\
           (void)legacy::g(InlLocal{});\n\
           (void)legacy::g(inl_lam);\n\
         }\n\
         int use() {\n\
           using namespace legacy;\n\
           non_inline_fn(); inline_fn();\n\
           C<X> cx; C<Ext> ce; C<X*> cxp; C<Ext*> cep;\n\
           return f(X{}) + f(Ext{}) + g(X{}) + g(Ext{})\n\
                + cx.m() + C<X>::sv + ce.m() + C<Ext>::sv\n\
                + cxp.m() + C<X*>::sv + cep.m() + C<Ext*>::sv\n\
                + PS<int*, X>::k + PS<int*, Ext>::k\n\
                + vt<X> + vt<Ext> + vt_inst<X> + vt_inst<Ext>\n\
                + vp<int*, X> + vp<int*, Ext>\n\
                + gt<X*>() + gt<const X&>() + gt<X[3]>() + gt<int(*)(X)>() + gt<int (X::*)()>()\n\
                + gt<Ext*>() + gt<const Ext&>() + gt<Ext[3]>() + gt<int(*)(Ext)>() + gt<int (Ext::*)()>()\n\
                + gt<TS<X>>() + gt<TS<X*>>() + gt<TS<Ext>>()\n\
                + pack_f(1, X{}) + pack_f(1, Ext{})\n\
                + tt_f<TT>() + tt_f<ExtTT>()\n\
                + g(anon_lam) + g(static_lam) + g(plain_global_lam) + g(inline_global_lam)\n\
                + nttp_ptr<&static_obj>() + nttp_ptr<&anon_var>() + nttp_ptr<&ext_obj>()\n\
                + nttp_ref<static_obj>() + nttp_ref<ext_obj>()\n\
                + nttp_fn<&static_fn>() + nttp_fn<&ext_fn>()\n\
                + class_nttp_f<Holder{&static_obj}>() + class_nttp_f<Holder{&ext_obj}>()\n\
                + anon_class_nttp_f<AnonHolder{1}>();\n\
         }\n",
    );
    let ast = &u.ast;
    let is_fn = |k: DeclKind| k.is_function();
    let is_cls =
        |k: DeclKind| matches!(k, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization);
    let is_var = |k: DeclKind| matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization);

    // 1. Function template explicit spec & implicit inst.
    let f_x = u.spec_of("f", "X", is_fn);
    let f_ext = u.spec_of("f", "Ext", is_fn);
    assert_eq!(ast.linkage(f_x), Linkage::Internal);
    assert!(ast.is_tu_local(f_x));
    assert_eq!(ast.linkage(f_ext), Linkage::External);
    assert!(!ast.is_tu_local(f_ext));
    // Visibility of a TU-local specialization under -fvisibility=hidden is Default.
    assert_eq!(visibility(ast, f_x, &opts(Visibility::Hidden, false)), Visibility::Default);
    assert_eq!(visibility(ast, f_ext, &opts(Visibility::Hidden, false)), Visibility::Hidden);

    assert_eq!(ast.linkage(u.spec_of("g", "X", is_fn)), Linkage::Internal);
    assert_eq!(ast.linkage(u.spec_of("g", "Ext", is_fn)), Linkage::External);

    // 2. Class template explicit spec, partial spec (itself & instantiation),
    //    implicit inst, plus their member functions and static data members.
    let c_x = u.spec_of("C", "X", is_cls);
    let c_ext = u.spec_of("C", "Ext", is_cls);
    assert_eq!(ast.linkage(c_x), Linkage::Internal);
    assert!(ast.is_tu_local(c_x));
    assert_eq!(ast.linkage(c_ext), Linkage::External);
    assert!(!ast.is_tu_local(c_ext));
    for m in u.all("m", |k| k == DeclKind::CXXMethod) {
        let Some(cls) = ast.decls.get(m).ctx() else { continue };
        if ast.spec_info(ast.first(cls)).is_some() {
            assert_eq!(ast.linkage(m), ast.linkage(cls), "member m inherits class linkage");
            assert_eq!(ast.is_tu_local(m), ast.is_tu_local(cls));
        }
    }
    for sv in u.vars("sv") {
        let Some(cls) = ast.decls.get(sv).ctx() else { continue };
        if ast.spec_info(ast.first(cls)).is_some() {
            assert_eq!(ast.linkage(sv), ast.linkage(cls), "static sv inherits class linkage");
            assert_eq!(ast.is_tu_local(sv), ast.is_tu_local(cls));
        }
    }
    // Partial specializations themselves (PS<T*, X> vs PS<T*, Ext>) and their instantiations.
    let ps_partials: Vec<DeclId> =
        u.all("PS", is_cls).into_iter().filter(|&d| ast.partial_spec_info(d).is_some()).collect();
    assert_eq!(ps_partials.len(), 2);
    assert_eq!(ast.linkage(ps_partials[0]), Linkage::Internal);
    assert!(ast.is_tu_local(ps_partials[0]));
    assert_eq!(ast.linkage(ps_partials[1]), Linkage::External);
    assert!(!ast.is_tu_local(ps_partials[1]));
    let ps_specs: Vec<DeclId> =
        u.all("PS", is_cls).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(ps_specs.len(), 2);
    assert_eq!(ps_specs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(ps_specs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    // 3. Variable template explicit spec, partial spec, implicit inst.
    assert_eq!(ast.linkage(u.spec_of("vt", "X", is_var)), Linkage::Internal);
    assert_eq!(ast.linkage(u.spec_of("vt", "Ext", is_var)), Linkage::External);
    assert_eq!(ast.linkage(u.spec_of("vt_inst", "X", is_var)), Linkage::Internal);
    assert_eq!(ast.linkage(u.spec_of("vt_inst", "Ext", is_var)), Linkage::External);
    let vp_partials: Vec<DeclId> =
        u.vars("vp").into_iter().filter(|&d| ast.partial_spec_info(d).is_some()).collect();
    assert_eq!(vp_partials.len(), 2);
    assert_eq!(ast.linkage(vp_partials[0]), Linkage::Internal);
    assert_eq!(ast.linkage(vp_partials[1]), Linkage::External);
    let vp_specs: Vec<DeclId> =
        u.vars("vp").into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(vp_specs.len(), 2);
    assert_eq!(vp_specs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(vp_specs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    // 4. Compound types & nested specializations (gt<...>):
    //    7 TU-local (X*, const X&, X[3], int(*)(X), int(X::*)(), TS<X>, TS<X*>)
    //    6 External (Ext*, const Ext&, Ext[3], int(*)(Ext), int(Ext::*)(), TS<Ext>).
    let gts: Vec<DeclId> =
        u.all("gt", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(gts.len(), 13);
    assert_eq!(gts.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 7);
    assert_eq!(gts.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 6);
    assert_eq!(gts.iter().filter(|&&d| ast.is_tu_local(d)).count(), 7);

    // 5. Parameter packs: pack_f<int, X> Internal, pack_f<int, Ext> External.
    let packs: Vec<DeclId> =
        u.all("pack_f", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(packs.len(), 2);
    assert_eq!(packs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(packs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    // 6. Template template arguments: tt_f<TT> Internal, tt_f<ExtTT> External.
    let tts: Vec<DeclId> =
        u.all("tt_f", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(tts.len(), 2);
    assert_eq!(tts.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(tts.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    // 7. Lambdas & local classes passed to g(T):
    //    TU-local (6): X, Local, block_lam, anon_lam, static_lam, plain_global_lam
    //    External (4): Ext, InlLocal, inl_lam, inline_global_lam
    let gs: Vec<DeclId> =
        u.all("g", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(gs.len(), 10);
    assert_eq!(gs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 6);
    assert_eq!(gs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 4);

    // 8. Pointer / reference / function-pointer / class NTTPs:
    let nttp_ptrs: Vec<DeclId> =
        u.all("nttp_ptr", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(nttp_ptrs.len(), 3);
    assert_eq!(nttp_ptrs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 2);
    assert_eq!(nttp_ptrs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    let nttp_refs: Vec<DeclId> =
        u.all("nttp_ref", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(nttp_refs.len(), 2);
    assert_eq!(nttp_refs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(nttp_refs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    let nttp_fns: Vec<DeclId> =
        u.all("nttp_fn", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(nttp_fns.len(), 2);
    assert_eq!(nttp_fns.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(nttp_fns.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    let class_nttps: Vec<DeclId> =
        u.all("class_nttp_f", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(class_nttps.len(), 2);
    assert_eq!(class_nttps.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);
    assert_eq!(class_nttps.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);

    let anon_class_nttps: Vec<DeclId> = u
        .all("anon_class_nttp_f", is_fn)
        .into_iter()
        .filter(|&d| ast.spec_info(d).is_some())
        .collect();
    assert_eq!(anon_class_nttps.len(), 1);
    assert_eq!(ast.linkage(anon_class_nttps[0]), Linkage::Internal);
    assert!(ast.is_tu_local(anon_class_nttps[0]));
}

/// WP-3899: `Ast::is_tu_local` ([basic.link]/14-15) for namespaces, variables,
/// functions, classes, local entities, closures, and non-entity declarations.
#[test]
fn is_tu_local_queries() {
    let u = parse(
        "namespace {\n\
           struct AnonS { int fld; };\n\
           enum AnonE { ae0 };\n\
           int anon_v = 1;\n\
           auto anon_lam = [](){};\n\
         }\n\
         namespace named {\n\
           struct ExtS { int efld; };\n\
           enum ExtE { ee0 };\n\
           using Alias = AnonS;\n\
           static int stat_v = 2;\n\
           const int const_v = 3;\n\
           extern const int ext_const_v = 4;\n\
           inline const int inl_const_v = 5;\n\
           int ext_v = 6;\n\
           inline auto inl_lam = [](){};\n\
           auto plain_lam = [](){};\n\
           void plain_fn(int p) {\n\
             int auto_loc = p;\n\
             static int stat_loc = 1;\n\
             struct PlainLocal {};\n\
             extern int blk_ext;\n\
             (void)auto_loc; (void)stat_loc; (void)blk_ext; (void)PlainLocal{};\n\
           }\n\
           inline void inl_fn() {\n\
             static int inl_stat_loc = 1;\n\
             struct InlLocal {};\n\
             (void)inl_stat_loc; (void)InlLocal{};\n\
           }\n\
           static inline void static_inl_fn() {\n\
             static int sinl_stat_loc = 1;\n\
             struct SInlLocal {};\n\
             (void)sinl_stat_loc; (void)SInlLocal{};\n\
           }\n\
         }\n",
    );
    let ast = &u.ast;
    // Unnamed vs named namespaces.
    let anon_ns =
        ast.decls.ids().find(|&d| ast.is_anonymous_namespace(d)).expect("unnamed namespace");
    assert!(ast.is_tu_local(anon_ns));
    assert!(!ast.is_tu_local(u.one(DeclKind::Namespace, "named")));

    // Types.
    assert!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "AnonS")));
    assert!(ast.is_tu_local(u.one(DeclKind::Enum, "AnonE")));
    assert!(!ast.is_tu_local(u.one(DeclKind::CXXRecord, "ExtS")));
    assert!(!ast.is_tu_local(u.one(DeclKind::Enum, "ExtE")));
    assert!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "PlainLocal")));
    assert!(!ast.is_tu_local(u.one(DeclKind::CXXRecord, "InlLocal")));
    assert!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "SInlLocal")));

    // Variables.
    assert!(ast.is_tu_local(u.vars("anon_v")[0]));
    assert!(ast.is_tu_local(u.vars("stat_v")[0]));
    assert!(ast.is_tu_local(u.vars("const_v")[0]));
    assert!(!ast.is_tu_local(u.vars("ext_const_v")[0]));
    assert!(!ast.is_tu_local(u.vars("inl_const_v")[0]));
    assert!(!ast.is_tu_local(u.vars("ext_v")[0]));
    assert!(ast.is_tu_local(u.vars("auto_loc")[0]));
    assert!(ast.is_tu_local(u.vars("stat_loc")[0]));
    assert!(!ast.is_tu_local(u.vars("blk_ext")[0]));
    assert!(!ast.is_tu_local(u.vars("inl_stat_loc")[0]));
    assert!(ast.is_tu_local(u.vars("sinl_stat_loc")[0]));

    // Closure types via variable types.
    let closure_of = |var: &str| ast.types.as_record(u.var_type(var)).expect("closure record");
    assert!(ast.is_tu_local(closure_of("anon_lam")));
    assert!(ast.is_tu_local(closure_of("plain_lam")));
    assert!(!ast.is_tu_local(closure_of("inl_lam")));

    // Non-entities per [basic.link]/14 answer false.
    assert!(!ast.is_tu_local(u.one(DeclKind::Field, "fld")));
    assert!(!ast.is_tu_local(u.one(DeclKind::Field, "efld")));
    assert!(!ast.is_tu_local(u.one(DeclKind::EnumConstant, "ae0")));
    assert!(!ast.is_tu_local(u.one(DeclKind::EnumConstant, "ee0")));
    assert!(!ast.is_tu_local(u.one(DeclKind::TypeAlias, "Alias")));
    assert!(!ast.is_tu_local(u.one(DeclKind::ParmVar, "p")));
}
