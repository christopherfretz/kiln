//! Semantic queries on the finished unit for tooling clients (spec/ast.md
//! §29; WP-3851): `Ast::is_var_definition` ([basic.def]/2),
//! `kiln_ast::assoc::associated_entities` ([basic.lookup.argdep]/3) and
//! `kiln_ast::visibility::visibility` (clang `getLVForDecl`). Each test
//! parses a TU, drops sema, and asks the `Ast` alone. The sources are
//! taken from the corpus tests of each rule (named per test).

use std::fmt::Write as _;
use std::sync::Arc;

use kiln_ast::assoc::{
    AssocIncompleteReason, AssocIncompleteReasons, AssocSet, add_type_associated,
    add_type_associated_concrete, associated_entities, associated_entities_with_bringers, std_meta,
};
use kiln_ast::decl::DeclKind;
use kiln_ast::types::ArgView;
use kiln_ast::visibility::{Visibility, VisibilityOptions, visibility};
use kiln_ast::{Ast, DeclId, QualType};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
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

fn parse_allow_warnings(src: &str) -> Unit {
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, &i, file, &engine, target, &opts);
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    drop(engine);
    Unit { ast, i }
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

    /// The declared type of the `idx`-th parameter of the unique function or
    /// function template named `fn_name`.
    fn fn_param_type(&self, fn_name: &str, idx: usize) -> QualType {
        let f = self
            .ast
            .decls
            .ids()
            .find(|&d| {
                let k = self.ast.decls.get(d).kind();
                (k == DeclKind::FunctionTemplate || k.is_function()) && self.name(d) == fn_name
            })
            .unwrap_or_else(|| panic!("missing function {fn_name}"));
        let pat = if self.ast.decls.get(f).kind() == DeclKind::FunctionTemplate {
            self.ast.template_info(f).and_then(|i| i.pattern).expect("function template pattern")
        } else {
            f
        };
        let fd = self.ast.decls.function(pat).expect("function data");
        let p = self
            .ast
            .lists
            .at::<DeclId>(fd.params, idx)
            .unwrap_or_else(|| panic!("{fn_name} missing param {idx}"));
        self.ast.decls.get(p).ty().expect("parameter has a type")
    }

    /// Formats `s` as sorted `(namespaces, classes, enums)`.
    fn format_assoc(&self, s: &AssocSet) -> (Vec<String>, Vec<String>, Vec<String>) {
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

    /// Formats `(ns_name, sorted_bringer_names)` pairs for `s`, sorted by `ns_name`.
    fn assoc_bringers(&self, s: &AssocSet) -> Vec<(String, Vec<String>)> {
        let by_ns = s.bringers_by_namespace();
        let mut out: Vec<(String, Vec<String>)> = s
            .namespaces
            .iter()
            .zip(by_ns)
            .map(|(&ns, bringers)| {
                let ns_name = if self.ast.decls.get(ns).kind() == DeclKind::TranslationUnit {
                    "::".to_owned()
                } else {
                    self.name(ns)
                };
                (ns_name, self.names(&bringers))
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// The names of the associated set of variable `n`'s type, as
    /// (namespaces, classes, enumerations); the global namespace is `::`.
    fn assoc_of(&self, n: &str) -> (Vec<String>, Vec<String>, Vec<String>) {
        let s: AssocSet = associated_entities(&self.ast, self.var_type(n));
        self.format_assoc(&s)
    }

    /// Asserts that `associated_entities_with_bringers` on `fn_name`'s `idx`-th
    /// parameter matches `(ns, cls, [])` and `br`.
    fn check_fn_param(
        &self,
        fn_name: &str,
        idx: usize,
        ns: &[&str],
        cls: &[&str],
        br: &[(&str, &[&str])],
    ) {
        let s = associated_entities_with_bringers(&self.ast, self.fn_param_type(fn_name, idx));
        assert_eq!(self.format_assoc(&s), (strs(ns), strs(cls), vec![]), "{fn_name}[{idx}] assoc");
        let exp: Vec<_> = br.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(self.assoc_bringers(&s), exp, "{fn_name}[{idx}] bringers");
    }

    /// The `idx`-th parameter type of the instantiated member function template
    /// `fn_name` inside the record type of variable `spec_var`.
    fn spec_member_param(&self, spec_var: &str, fn_name: &str, idx: usize) -> QualType {
        let rec = self.ast.types.as_record(self.var_type(spec_var)).expect("record");
        let def = self.ast.definition(rec).expect("spec definition");
        let f = self
            .ast
            .decls
            .ids()
            .find(|&d| {
                self.ast.decls.get(d).ctx() == Some(def)
                    && self.ast.decls.get(d).kind() == DeclKind::FunctionTemplate
                    && self.name(d) == fn_name
            })
            .unwrap_or_else(|| panic!("missing instantiated member template {fn_name}"));
        let pat = self.ast.template_info(f).and_then(|i| i.pattern).expect("pattern");
        let fd = self.ast.decls.function(pat).expect("fn data");
        let p = self.ast.lists.at::<DeclId>(fd.params, idx).expect("param");
        self.ast.decls.get(p).ty().expect("param ty")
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

/// [basic.stc.thread]/1 (WP-4396): block-scope `extern thread_local` names a
/// namespace-scope variable and is NOT a static local, whereas block-scope
/// `static thread_local` and `thread_local` (without `extern`) ARE static
/// locals.
#[test]
fn is_static_local_thread_local() {
    let u = parse(
        "void f() {\n\
           extern thread_local int etl;\n\
           static thread_local int stl = 1;\n\
           thread_local int tl = 2;\n\
           extern int e;\n\
           (void)etl; (void)stl; (void)tl; (void)e;\n\
         }\n",
    );
    let ast = &u.ast;
    assert!(!ast.is_static_local(u.vars("etl")[0]));
    assert!(ast.is_static_local(u.vars("stl")[0]));
    assert!(ast.is_static_local(u.vars("tl")[0]));
    assert!(!ast.is_static_local(u.vars("e")[0]));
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
    let sp = associated_entities_with_bringers(&u.ast, u.var_type("p"));
    assert_eq!(u.format_assoc(&sp).1, strs(&["D"]));
    assert!(sp.is_incomplete());
    assert_eq!(sp.incomplete_reasons(), AssocIncompleteReasons::UNINSTANTIATED_SPECIALIZATION);

    let sq = associated_entities_with_bringers(&u.ast, u.var_type("q"));
    assert_eq!(u.format_assoc(&sq).1, strs(&["Base", "D"]));
    assert_eq!(u.format_assoc(&sq).0, strs(&["b", "d"]));
    assert!(sq.is_complete());
    assert_eq!(sq.incomplete_reasons(), AssocIncompleteReasons::NONE);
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
        let s = associated_entities_with_bringers(&u.ast, u.var_type(v));
        let (ns, cls, en) = u.format_assoc(&s);
        assert_eq!(ns, strs(&["meta"]), "{v}");
        assert!(cls.is_empty());
        assert_eq!(en, strs(&["operators"]), "{v}");
        assert!(s.is_complete(), "{v}");
    }
}

/// WP-4808 ([basic.lookup.argdep]/3.2): dependent class template-id parameter
/// types (`const ErrorOr<T>&` and compound wrappers, aliases, inline
/// namespaces, concrete vs dependent template arguments, nested classes/enums
/// of known class templates) contribute every namespace/entity guaranteed
/// across all specializations, with the class template or nested member as
/// bringer, while bare template parameters and dependent member names on
/// unknown types contribute nothing.
#[test]
fn associated_entities_dependent_template_id_and_wrappers() {
    let u = parse(
        "namespace legacy {\n\
           template<class T> struct ErrorOr {\n\
             friend bool eq_injected(const ErrorOr&, int);\n\
           };\n\
           template<class T, class E> bool operator==(const ErrorOr<T>&, E);\n\
         }\n\
         namespace host_ns {\n\
           struct Host {\n\
             template<class T> struct Box {};\n\
           };\n\
         }\n\
         namespace alias_ns {\n\
           template<class X> using ErrorAlias = legacy::ErrorOr<X>;\n\
           template<class X> using Id = X;\n\
         }\n\
         namespace outer_inl {\n\
           inline namespace v1 {\n\
             template<class T> struct InlError {};\n\
           }\n\
         }\n\
         namespace parent_with_inl {\n\
           template<class T> struct ParentError {};\n\
           inline namespace v2 {}\n\
         }\n\
         template<class T, int N>\n\
         void f_wrappers(\n\
           const legacy::ErrorOr<T>& p_lref,\n\
           legacy::ErrorOr<T>&& p_rref,\n\
           const volatile legacy::ErrorOr<T>* p_ptr,\n\
           legacy::ErrorOr<T> (&p_carr)[3],\n\
           legacy::ErrorOr<T> (&p_darr)[N],\n\
           legacy::ErrorOr<T> (*p_iarr)[],\n\
           void (*p_fn_param)(const legacy::ErrorOr<T>&),\n\
           legacy::ErrorOr<T> (*p_fn_ret)(),\n\
           int legacy::ErrorOr<T>::* p_mptr_cls,\n\
           legacy::ErrorOr<T> host_ns::Host::* p_mptr_val,\n\
           const alias_ns::ErrorAlias<T>& p_alias,\n\
           const alias_ns::Id<T>& p_id_alias,\n\
           const outer_inl::InlError<T>& p_inl,\n\
           const parent_with_inl::ParentError<T>& p_parent_inl,\n\
           const host_ns::Host::Box<T>& p_member_ct\n\
         );\n",
    );

    // 1. Exact `operator==(const ErrorOr<T>&, E)` repro + exact ClassTemplate bringer.
    let error_or_ct = u.one(DeclKind::ClassTemplate, "ErrorOr");
    let legacy_ns = u.one(DeclKind::Namespace, "legacy");
    let op_eq_p0 = u.fn_param_type("operator==", 0);
    let op_eq_p1 = u.fn_param_type("operator==", 1);
    let s0 = associated_entities_with_bringers(&u.ast, op_eq_p0);
    assert_eq!(s0.namespaces, vec![legacy_ns]);
    assert!(s0.classes.is_empty());
    assert!(s0.enums.is_empty());
    assert_eq!(s0.bringers_by_namespace(), vec![vec![error_or_ct]]);
    // Verify `add_type_associated` directly with `AssocSet::with_bringers()` agrees.
    let mut s0_via_add = AssocSet::with_bringers();
    add_type_associated(&u.ast, op_eq_p0, &mut s0_via_add, 0, &|| std_meta(&u.ast));
    assert_eq!(s0_via_add.namespaces, vec![legacy_ns]);
    assert_eq!(s0_via_add.bringers_by_namespace(), vec![vec![error_or_ct]]);
    // Bare template parameter `E` contributes nothing.
    let s1 = associated_entities_with_bringers(&u.ast, op_eq_p1);
    assert!(s1.namespaces.is_empty() && s1.classes.is_empty() && s1.enums.is_empty());

    // Injected-class-name inside `ErrorOr<T>` friend declaration.
    let s_inj = associated_entities_with_bringers(&u.ast, u.fn_param_type("eq_injected", 0));
    assert_eq!(s_inj.namespaces, vec![legacy_ns]);
    assert_eq!(s_inj.bringers_by_namespace(), vec![vec![error_or_ct]]);

    // 2. Compound wrappers around `ErrorOr<T>`: ref, rref, cv-ptr, const/dep/incomplete arrays,
    //    function param & return, member pointer class.
    for idx in 0..9 {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["legacy"]), vec![], vec![]), "wrapper {idx}");
        assert_eq!(
            u.assoc_bringers(&s),
            vec![("legacy".to_owned(), strs(&["ErrorOr"]))],
            "wrapper bringer {idx}"
        );
    }
    // Member pointer `ErrorOr<T> Host::*` associates both `Host` (host_ns) and `ErrorOr` (legacy).
    let s_mp = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 9));
    assert_eq!(u.format_assoc(&s_mp), (strs(&["host_ns", "legacy"]), strs(&["Host"]), vec![]));
    assert_eq!(
        u.assoc_bringers(&s_mp),
        vec![("host_ns".to_owned(), strs(&["Host"])), ("legacy".to_owned(), strs(&["ErrorOr"])),]
    );

    // 3. Alias template expanding to `ErrorOr<T>` associates `legacy` (NOT `alias_ns`);
    //    identity alias `Id<T>` associates nothing.
    let s_alias = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 10));
    assert_eq!(u.format_assoc(&s_alias), (strs(&["legacy"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_alias), vec![("legacy".to_owned(), strs(&["ErrorOr"]))]);
    let s_id = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 11));
    assert_eq!(u.format_assoc(&s_id), (vec![], vec![], vec![]));

    // 4. Inline namespace transparency (both upward from inline ns and downward to inline child).
    let s_inline_ns = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 12));
    assert_eq!(u.format_assoc(&s_inline_ns), (strs(&["outer_inl", "v1"]), vec![], vec![]));
    assert_eq!(
        u.assoc_bringers(&s_inline_ns),
        vec![("outer_inl".to_owned(), strs(&["InlError"])), ("v1".to_owned(), strs(&["InlError"])),]
    );
    let s_pinl = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 13));
    assert_eq!(u.format_assoc(&s_pinl), (strs(&["parent_with_inl", "v2"]), vec![], vec![]));
    assert_eq!(
        u.assoc_bringers(&s_pinl),
        vec![
            ("parent_with_inl".to_owned(), strs(&["ParentError"])),
            ("v2".to_owned(), strs(&["ParentError"])),
        ]
    );

    // 5. Member class template inside concrete non-templated class `Host`.
    let s_mct = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_wrappers", 14));
    assert_eq!(u.format_assoc(&s_mct), (strs(&["host_ns"]), strs(&["Host"]), vec![]));
    assert_eq!(u.assoc_bringers(&s_mct), vec![("host_ns".to_owned(), strs(&["Box", "Host"]))]);
}

/// WP-4808 ([basic.lookup.argdep]/3.2–/3.3): nested classes/enums/templates of
/// known class templates, concrete vs dependent template arguments, pack
/// expansions, and negative controls (`T`, `typename T::Inner`, alias members,
/// redefined explicit specialization, template-template parameter `TT<T>`).
#[test]
fn associated_entities_dependent_nested_args_and_controls() {
    let u = parse(
        "namespace arg_ns { struct Tag {}; }\n\
         namespace box_ns { template<class X> struct Box {}; }\n\
         namespace outer_ns {\n\
           template<class T, class U = int> struct Outer {\n\
             struct Inner {};\n\
             enum class Kind { A };\n\
             struct Mid { struct Deep {}; };\n\
             template<class V> struct Nested {};\n\
             using value_type = T;\n\
             template<class V> using NestedAlias = V;\n\
           };\n\
         }\n\
         namespace spec_ns {\n\
           template<class T> struct Special { struct Inner {}; struct Mid { struct Deep {}; }; };\n\
           template<> struct Special<int> { using Inner = int; struct Mid { using Deep = int; }; };\n\
         }\n\
         namespace legacy {\n\
           template<class T, class U> struct Pair {};\n\
           template<class... Us> struct Tuple {};\n\
           template<template<class> class C, class T> struct Apply {};\n\
         }\n\
         template<class T, class U, template<class> class TT, class... Ts>\n\
         void f_dep(\n\
           const typename outer_ns::Outer<T, arg_ns::Tag>::Inner& p_nested_cls,\n\
           typename outer_ns::Outer<T>::Kind p_nested_enum,\n\
           const typename outer_ns::Outer<T>::Mid::Deep& p_deep_cls,\n\
           const typename outer_ns::Outer<T>::template Nested<U>& p_nested_tmpl,\n\
           const typename outer_ns::Outer<T>::template Nested<arg_ns::Tag>& p_nested_tmpl_arg,\n\
           typename outer_ns::Outer<T>::value_type p_alias_mem,\n\
           typename outer_ns::Outer<T>::template NestedAlias<U> p_alias_tmpl_mem,\n\
           typename spec_ns::Special<T>::Inner p_redef_spec,\n\
           const legacy::Pair<T, arg_ns::Tag>& p_pair_concrete_arg,\n\
           const legacy::Pair<T, U>& p_pair_dep_args,\n\
           const legacy::Pair<T, box_ns::Box<T>>& p_pair_nested_dep_tmpl,\n\
           const legacy::Tuple<box_ns::Box<Ts>...>& p_tuple_pack_exp,\n\
           const legacy::Apply<box_ns::Box, T>& p_apply_tt_arg,\n\
           T p_bare_t,\n\
           const T& p_const_ref_t,\n\
           typename T::Inner p_t_inner,\n\
           typename T::A::B p_t_ab,\n\
           typename T::template Nested<U> p_t_nested,\n\
           const TT<T>& p_tt_param,\n\
           typename spec_ns::Special<T>::Mid::Deep p_redef_deep,\n\
           const box_ns::Box<Ts>&... p_param_pack\n\
         );\n",
    );

    // Nested class of `Outer<T, arg_ns::Tag>`: associates `outer_ns` (NOT `arg_ns`!).
    let s0 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 0));
    assert_eq!(u.format_assoc(&s0), (strs(&["outer_ns"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s0), vec![("outer_ns".to_owned(), strs(&["Inner", "Outer"]))]);

    // Nested enum of `Outer<T>`.
    let s1 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 1));
    assert_eq!(u.format_assoc(&s1), (strs(&["outer_ns"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s1), vec![("outer_ns".to_owned(), strs(&["Kind", "Outer"]))]);

    // Doubly nested `Outer<T>::Mid::Deep`.
    let s2 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 2));
    assert_eq!(u.format_assoc(&s2), (strs(&["outer_ns"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s2), vec![("outer_ns".to_owned(), strs(&["Deep", "Mid"]))]);

    // Nested member class template `Outer<T>::template Nested<U>` & `<arg_ns::Tag>`.
    let s3 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 3));
    assert_eq!(u.format_assoc(&s3), (strs(&["outer_ns"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s3), vec![("outer_ns".to_owned(), strs(&["Nested"]))]);
    let s4 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 4));
    assert_eq!(u.format_assoc(&s4), (strs(&["arg_ns", "outer_ns"]), strs(&["Tag"]), vec![]));

    // Alias / alias-template members and specialization-redefined `Inner` contribute nothing.
    for idx in [5, 6, 7] {
        let s = associated_entities(&u.ast, u.fn_param_type("f_dep", idx));
        assert_eq!(u.format_assoc(&s), (vec![], vec![], vec![]), "alias/redef {idx}");
    }

    // Non-dependent concrete template arg (`Pair<T, arg_ns::Tag>`) vs dependent args (`Pair<T, U>`).
    let s8 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 8));
    assert_eq!(u.format_assoc(&s8), (strs(&["arg_ns", "legacy"]), strs(&["Tag"]), vec![]));
    assert_eq!(
        u.assoc_bringers(&s8),
        vec![("arg_ns".to_owned(), strs(&["Tag"])), ("legacy".to_owned(), strs(&["Pair"]))]
    );
    let s9 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 9));
    assert_eq!(u.format_assoc(&s9), (strs(&["legacy"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s9), vec![("legacy".to_owned(), strs(&["Pair"]))]);

    // Nested dependent template-id arg (`Pair<T, box_ns::Box<T>>`) guarantees both namespaces.
    let s10 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 10));
    assert_eq!(u.format_assoc(&s10), (strs(&["box_ns", "legacy"]), vec![], vec![]));
    assert_eq!(
        u.assoc_bringers(&s10),
        vec![("box_ns".to_owned(), strs(&["Box"])), ("legacy".to_owned(), strs(&["Pair"]))]
    );

    // Pack expansion inside template args (`Tuple<box_ns::Box<Ts>...>`): empty pack drops `Box`,
    // so only `legacy` (`Tuple`) is guaranteed.
    let s11 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 11));
    assert_eq!(u.format_assoc(&s11), (strs(&["legacy"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s11), vec![("legacy".to_owned(), strs(&["Tuple"]))]);

    // Concrete template-template argument (`Apply<box_ns::Box, T>`).
    let s12 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 12));
    assert_eq!(u.format_assoc(&s12), (strs(&["box_ns", "legacy"]), vec![], vec![]));
    assert_eq!(
        u.assoc_bringers(&s12),
        vec![("box_ns".to_owned(), strs(&["Box"])), ("legacy".to_owned(), strs(&["Apply"]))]
    );

    // Negative controls: bare `T`, `const T&`, `T::Inner`, `T::A::B`, `T::Nested<U>`,
    // template-template parameter `TT<T>`, and doubly-nested specialization
    // redefinition `Special<T>::Mid::Deep` all contribute nothing.
    for idx in 13..=19 {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", idx));
        assert_eq!(u.format_assoc(&s), (vec![], vec![], vec![]), "negative control {idx}");
        assert!(s.bringers_by_namespace().is_empty(), "negative control bringers {idx}");
    }

    // Pack-expansion parameter (`const box_ns::Box<Ts>&...`, WP-4926): contributes
    // the associated entities of its pattern (`box_ns` with bringer `Box`).
    let s20 = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep", 20));
    assert_eq!(u.format_assoc(&s20), (strs(&["box_ns"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s20), vec![("box_ns".to_owned(), strs(&["Box"]))]);
}

/// WP-4808 (`[basic.lookup.argdep]/3.2`, `[temp.expl.spec]`,
/// `[temp.spec.partial.member]`): explicit specializations of member classes,
/// explicit/partial specializations of member class templates along
/// intermediate path segments, and member class templates / nested classes
/// inside class template partial specializations.
#[test]
fn associated_entities_member_specializations_and_partial_spec_owners() {
    let u = parse(
        "namespace other {\n\
           struct Z {};\n\
           struct Base { using Deep = Z; };\n\
         }\n\
         namespace lib {\n\
           template<class T> struct Outer {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct Outer<int>::Mid { using Deep = other::Z; };\n\
           template<class T> struct OuterFwd {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct OuterFwd<int>::Mid;\n\
           template<class T> struct OuterBase {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct OuterBase<int>::Mid : other::Base {};\n\
           template<class T> struct OuterOk {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct OuterOk<int>::Mid { struct Deep {}; };\n\
           OuterOk<double> implicit_outer_ok;\n\
           template<class T> struct O2 {\n\
             template<class V> struct Nested { struct Deep {}; };\n\
           };\n\
           template<> template<> struct O2<int>::Nested<int> { using Deep = other::Z; };\n\
           template<class T> struct O3 {\n\
             template<class V> struct Nested { struct Deep {}; };\n\
           };\n\
           template<class T> template<class V>\n\
           struct O3<T>::Nested<V*> { using Deep = other::Z; };\n\
           template<class T> struct O4 {\n\
             template<class V> struct Nested { struct Deep {}; };\n\
           };\n\
           template<> template<class V> struct O4<int>::Nested { using Deep = other::Z; };\n\
           template<class T> struct O5 {\n\
             template<class V> struct Nested { struct Deep {}; };\n\
           };\n\
           template<template<class> class C, class T> struct Apply {};\n\
           template<class T> struct Gen {\n\
             struct Inner {};\n\
           };\n\
           template<class T> struct Gen<T*> {\n\
             template<class U> struct N {};\n\
             struct Inner {\n\
               template<class U> struct M {};\n\
               void imf(const M<T>&);\n\
             };\n\
             void pf(const N<T>&);\n\
             void pf_apply(const Apply<N, T>&);\n\
           };\n\
         }\n\
         template<class T, class U>\n\
         void f_mem_specs(\n\
           typename lib::Outer<T>::Mid::Deep p_mem_cls_redef,\n\
           typename lib::OuterFwd<T>::Mid::Deep p_mem_cls_fwd,\n\
           typename lib::OuterBase<T>::Mid::Deep p_mem_cls_base,\n\
           typename lib::OuterOk<T>::Mid::Deep p_mem_cls_ok,\n\
           typename lib::O2<T>::template Nested<U>::Deep p_mem_tmpl_expl,\n\
           typename lib::O3<T>::template Nested<U>::Deep p_mem_tmpl_partial,\n\
           typename lib::O4<T>::template Nested<U>::Deep p_mem_tmpl_own_expl,\n\
           typename lib::O5<T>::template Nested<U>::Deep p_mem_tmpl_ok,\n\
           const typename lib::Gen<T*>::Inner& p_ps_inner\n\
         );\n",
    );

    // Explicit specialization of member class (`Outer<int>::Mid`), forward-declared
    // explicit member class spec (`OuterFwd<int>::Mid`), base-inheriting explicit
    // member class spec (`OuterBase<int>::Mid`), explicit spec of member class
    // template (`O2<int>::Nested<int>`), partial spec of member class template
    // (`O3<T>::Nested<V*>`), and explicit spec of member class template itself
    // (`O4<int>::Nested`) must all suppress guaranteed associated entities.
    for idx in [0, 1, 2, 4, 5, 6] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_mem_specs", idx));
        assert_eq!(u.format_assoc(&s), (vec![], vec![], vec![]), "redefined member spec {idx}");
        assert!(s.bringers_by_namespace().is_empty(), "redefined member spec bringers {idx}");
    }

    // Positive controls: `OuterOk<int>::Mid` still declares `struct Deep`, and
    // `OuterOk<double>` is an ordinary implicit instantiation; `O5<T>::Nested<U>::Deep`
    // has no conflicting specialization.
    let s_ok_mid = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_mem_specs", 3));
    assert_eq!(u.format_assoc(&s_ok_mid), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_ok_mid), vec![("lib".to_owned(), strs(&["Deep", "Mid"]))]);

    let s_ok_nested = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_mem_specs", 7));
    assert_eq!(u.format_assoc(&s_ok_nested), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_ok_nested), vec![("lib".to_owned(), strs(&["Deep", "Nested"]))]);

    // Member class template of a partial specialization (`Gen<T*>::N<T>`):
    // must NOT add `Gen<T*>` to `classes` or as a bringer.
    let s_pf = associated_entities_with_bringers(&u.ast, u.fn_param_type("pf", 0));
    assert_eq!(u.format_assoc(&s_pf), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_pf), vec![("lib".to_owned(), strs(&["N"]))]);

    // Member class template inside a nested class of a partial specialization
    // (`Gen<T*>::Inner::M<T>`): must NOT add `Inner` or `Gen<T*>` to `classes`.
    let s_imf = associated_entities_with_bringers(&u.ast, u.fn_param_type("imf", 0));
    assert_eq!(u.format_assoc(&s_imf), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_imf), vec![("lib".to_owned(), strs(&["M"]))]);

    // Template-template argument naming a member class template of a partial
    // specialization (`Apply<N, T>` inside `Gen<T*>`): must NOT add `Gen<T*>`.
    let s_pf_apply = associated_entities_with_bringers(&u.ast, u.fn_param_type("pf_apply", 0));
    assert_eq!(u.format_assoc(&s_pf_apply), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_pf_apply), vec![("lib".to_owned(), strs(&["Apply", "N"]))]);

    // Dependent nested class of a partial specialization (`typename Gen<T*>::Inner`).
    let s_ps_inner = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_mem_specs", 8));
    assert_eq!(u.format_assoc(&s_ps_inner), (strs(&["lib"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&s_ps_inner), vec![("lib".to_owned(), strs(&["Gen", "Inner"]))]);
}

/// WP-4862 (`[basic.lookup.argdep]/3`): inside a class template definition,
/// current-instantiation records/enums and their nested members are templated
/// patterns, not concrete classes or enums. They contribute only their
/// guaranteed enclosing namespaces and never leak pattern classes, enums,
/// bases, or friends.
#[test]
fn associated_entities_templated_pattern_records_and_enums() {
    let u = parse(
        "template<class T> struct Outer {\n\
           struct Inner {};\n\
           template<class... Us> void g_repro(const Inner&, const Inner&);\n\
           void g_self(const Outer&);\n\
         };\n\
         namespace base_ns { struct OuterBase {}; struct InnerBase {}; }\n\
         namespace box_ns { template<class X> struct Box {}; }\n\
         namespace ns {\n\
           template<class T> struct OuterWithBase : base_ns::OuterBase {\n\
             struct Inner : base_ns::InnerBase { friend void h_friend(Inner); };\n\
             struct Mid {\n\
               struct Deep : base_ns::InnerBase {};\n\
               enum MidE { m0 };\n\
               void g_deep(const Deep&);\n\
               void g_mid_enum(MidE);\n\
             };\n\
             enum E { e0 };\n\
             enum class EC { e0 };\n\
             template<class U> struct MemberTpl {\n\
               struct Sub : base_ns::InnerBase {};\n\
               enum SubE { s0 };\n\
               void g_mt_self(const MemberTpl&);\n\
               void g_mt_sub(const Sub&);\n\
               void g_mt_sube(SubE);\n\
             };\n\
             void g_inner_base(const Inner&);\n\
             void g_outer_enum(E, EC);\n\
             void g_memtpl_int(const MemberTpl<int>&);\n\
             void g_box_inner(const box_ns::Box<Inner>&);\n\
           };\n\
         }\n",
    );

    // Exact current-instantiation member type repro in global namespace + injected-class-name.
    let outer_ct = u.one(DeclKind::ClassTemplate, "Outer");
    let repro_ty = u.fn_param_type("g_repro", 0);
    let repro_assoc = associated_entities_with_bringers(&u.ast, repro_ty);
    assert_eq!(u.format_assoc(&repro_assoc), (strs(&["::"]), vec![], vec![]));
    assert_eq!(u.assoc_bringers(&repro_assoc), vec![("::".to_owned(), strs(&["Inner", "Outer"]))]);
    assert!(repro_assoc.bringers_by_namespace()[0].contains(&outer_ct));

    let mut concrete_assoc = AssocSet::with_bringers();
    add_type_associated_concrete(&u.ast, repro_ty, &mut concrete_assoc, 0, &|| std_meta(&u.ast));
    assert!(
        concrete_assoc.namespaces.is_empty()
            && concrete_assoc.classes.is_empty()
            && concrete_assoc.enums.is_empty()
    );

    let self_assoc = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_self", 0));
    assert_eq!(u.format_assoc(&self_assoc), (strs(&["::"]), vec![], vec![]));
    assert_eq!(self_assoc.bringers_by_namespace(), vec![vec![outer_ct]]);

    // Nested members, bases, friends, member enums, and member class templates.
    for (fn_name, idx) in [
        ("g_inner_base", 0),
        ("g_deep", 0),
        ("g_mid_enum", 0),
        ("g_outer_enum", 0),
        ("g_outer_enum", 1),
        ("g_mt_self", 0),
        ("g_mt_sub", 0),
        ("g_mt_sube", 0),
        ("g_memtpl_int", 0),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(&["ns"]), vec![], vec![]), "{fn_name}[{idx}]");
    }
    let box_inner = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_box_inner", 0));
    assert_eq!(u.format_assoc(&box_inner), (strs(&["box_ns", "ns"]), vec![], vec![]));
}

/// WP-4862 (`[basic.lookup.argdep]/3`): class template partial specialization
/// members, function-template local classes/enums, and out-of-line member class
/// definitions contribute only guaranteed namespaces (plus concrete partial-spec
/// template arguments on the partial specialization itself).
#[test]
fn associated_entities_templated_partial_specs_and_locals() {
    let u = parse(
        "namespace base_ns { struct OuterBase {}; struct InnerBase {}; }\n\
         namespace arg_ns { struct Tag {}; }\n\
         namespace ps_ns {\n\
           template<class T> struct Ps { struct Inner {}; };\n\
           template<class T> struct Ps<T*> : base_ns::OuterBase {\n\
             struct Inner : base_ns::InnerBase {};\n\
             enum E { e0 };\n\
             void g_ps_self(const Ps&);\n\
             void g_ps_inner(const Inner&);\n\
             void g_ps_enum(E);\n\
           };\n\
           template<class T, class U> struct PsPair {};\n\
           template<class T> struct PsPair<T, arg_ns::Tag> {\n\
             struct Inner {};\n\
             void g_ps_pair_self(const PsPair&);\n\
             void g_ps_pair_inner(const Inner&);\n\
           };\n\
         }\n\
         namespace fn_ns {\n\
           template<class T> void fn_tpl() {\n\
             struct Local : base_ns::InnerBase {\n\
               struct Sub {};\n\
               enum LE { a };\n\
               void g_local_m(const Local&, const Sub&, LE);\n\
             };\n\
             enum FnE { b };\n\
             void g_local_fn(const Local&, FnE);\n\
           }\n\
           template<class T> struct CWithMethod {\n\
             void m() {\n\
               struct MethodLocal : base_ns::InnerBase { void g_method_local(const MethodLocal&); };\n\
             }\n\
           };\n\
         }\n\
         namespace ool_ns {\n\
           template<class T> struct FwdOuter;\n\
           template<class T> struct FwdOuter {\n\
             struct Inner;\n\
             void g_ool_fwd(const Inner&);\n\
           };\n\
           template<class T> struct FwdOuter<T>::Inner {\n\
             struct Deep : base_ns::InnerBase {};\n\
             void g_ool_deep(const Deep&);\n\
             void g_ool_compound(int Deep::*, void (*)(const Deep&));\n\
           };\n\
         }\n",
    );

    for fn_name in ["g_ps_self", "g_ps_inner", "g_ps_enum", "g_ps_pair_inner"] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, 0));
        assert_eq!(u.format_assoc(&s), (strs(&["ps_ns"]), vec![], vec![]), "{fn_name}");
    }
    let ps_pair = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_ps_pair_self", 0));
    assert_eq!(u.format_assoc(&ps_pair), (strs(&["arg_ns", "ps_ns"]), strs(&["Tag"]), vec![]));

    for (fn_name, idx) in [
        ("g_local_m", 0),
        ("g_local_m", 1),
        ("g_local_m", 2),
        ("g_local_fn", 0),
        ("g_local_fn", 1),
        ("g_method_local", 0),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(&["fn_ns"]), vec![], vec![]), "{fn_name}[{idx}]");
    }

    for (fn_name, idx) in
        [("g_ool_fwd", 0), ("g_ool_deep", 0), ("g_ool_compound", 0), ("g_ool_compound", 1)]
    {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(&["ool_ns"]), vec![], vec![]), "{fn_name}[{idx}]");
    }
}

/// WP-4862 (`[basic.lookup.argdep]/3`, `[namespace.def]/7`): inline namespace
/// chains with transparent `extern "C++"` wrappers, member templates of
/// concrete classes, explicit member specializations, and concrete controls.
#[test]
fn associated_entities_templated_inline_ns_and_concrete_controls() {
    let u = parse(
        "namespace base_ns { struct InnerBase {}; }\n\
         namespace other { struct B {}; }\n\
         namespace legacy { inline namespace v1 { extern \"C++\" {\n\
           template<class T> struct InlOuter {\n\
             struct Inner {}; enum E { x };\n\
             void g_inl_inner(const Inner&, E);\n\
           };\n\
         } } }\n\
         namespace deep_legacy { inline namespace v1 { inline namespace v2 {\n\
           template<class T> struct DeepInlOuter {\n\
             struct Inner {}; void g_deep_inl(const Inner&);\n\
           };\n\
         } } }\n\
         namespace host_ns { struct Host {\n\
           template<class T> struct HostOuter {\n\
             struct Inner {};\n\
             void g_host_outer(const HostOuter&);\n\
             void g_host_inner(const Inner&);\n\
           };\n\
         }; }\n\
         namespace spec_test {\n\
           template<class T> struct SpecOuter {\n\
             struct Inner : base_ns::InnerBase {}; enum E { e0 };\n\
             void g_dep(const Inner&, E);\n\
           };\n\
           template<> struct SpecOuter<int>::Inner : other::B {};\n\
           SpecOuter<double>::Inner inst_inner;\n\
           SpecOuter<int>::Inner expl_inner;\n\
           SpecOuter<double>::E inst_enum;\n\
           void concrete_expl(const SpecOuter<int>::Inner&);\n\
           void concrete_inst(const SpecOuter<double>::Inner&, SpecOuter<double>::E);\n\
         }\n\
         namespace concrete_ctrl_ns {\n\
           template<class T> struct HasFriend { friend struct ConcreteFriend; };\n\
           struct ConcreteFriend {};\n\
           void g_concrete_friend(const ConcreteFriend&);\n\
           template<class T> struct FullSpec { struct Inner {}; };\n\
           template<> struct FullSpec<int> {\n\
             struct Inner {}; void g_full_spec_inner(const Inner&);\n\
           };\n\
           void non_tpl_fn() {\n\
             struct ConcreteLocal {}; void g_concrete_local(const ConcreteLocal&);\n\
           }\n\
         }\n",
    );

    // Inline namespace chains + transparent `extern "C++"` ([namespace.def]/7).
    for idx in [0, 1] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_inl_inner", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["legacy", "v1"]), vec![], vec![]), "inl[{idx}]");
    }
    let deep_inl = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_deep_inl", 0));
    assert_eq!(u.format_assoc(&deep_inl), (strs(&["deep_legacy", "v1", "v2"]), vec![], vec![]));

    // Member class template of concrete `Host`: `HostOuter` associates `Host`, `Inner` does not.
    let host_outer = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_host_outer", 0));
    assert_eq!(u.format_assoc(&host_outer), (strs(&["host_ns"]), strs(&["Host"]), vec![]));
    let host_inner = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_host_inner", 0));
    assert_eq!(u.format_assoc(&host_inner), (strs(&["host_ns"]), vec![], vec![]));

    // Explicit member specialization vs implicit instantiation vs dependent pattern.
    for idx in [0, 1] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_dep", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["spec_test"]), vec![], vec![]), "g_dep[{idx}]");
    }
    let expl_assoc = associated_entities_with_bringers(&u.ast, u.fn_param_type("concrete_expl", 0));
    assert_eq!(
        u.format_assoc(&expl_assoc),
        (strs(&["other", "spec_test"]), strs(&["B", "Inner", "SpecOuter"]), vec![])
    );
    let inst_cls = associated_entities_with_bringers(&u.ast, u.fn_param_type("concrete_inst", 0));
    assert_eq!(
        u.format_assoc(&inst_cls),
        (strs(&["base_ns", "spec_test"]), strs(&["Inner", "InnerBase", "SpecOuter"]), vec![])
    );
    let inst_enum = associated_entities_with_bringers(&u.ast, u.fn_param_type("concrete_inst", 1));
    assert_eq!(
        u.format_assoc(&inst_enum),
        (strs(&["spec_test"]), strs(&["SpecOuter"]), strs(&["E"]))
    );

    // Concrete controls: friend class declared in template, full explicit spec, non-template local.
    let friend_assoc =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("g_concrete_friend", 0));
    assert_eq!(
        u.format_assoc(&friend_assoc),
        (strs(&["concrete_ctrl_ns"]), strs(&["ConcreteFriend"]), vec![])
    );
    let full_spec =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("g_full_spec_inner", 0));
    assert_eq!(
        u.format_assoc(&full_spec),
        (strs(&["concrete_ctrl_ns"]), strs(&["FullSpec", "Inner"]), vec![])
    );
    let local_assoc =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("g_concrete_local", 0));
    assert_eq!(
        u.format_assoc(&local_assoc),
        (strs(&["concrete_ctrl_ns"]), strs(&["ConcreteLocal"]), vec![])
    );
}

/// WP-4889 (`[basic.lookup.argdep]/3`): local classes, local enums, and
/// nested-lambda locals declared inside lambdas in variable-template
/// initializers, variable-template partial specialization initializers, and
/// function-template default arguments are templated patterns and contribute
/// only their guaranteed enclosing namespace (no pattern classes, enums, or
/// bases).
#[test]
fn associated_entities_templated_lambda_locals_var_and_default_arg() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace vt_ns {\n\
           template<class T> int vt = [] {\n\
             struct L : base_ns::B {\n\
               struct Sub : base_ns::B {};\n\
               enum SubE { s0 };\n\
               void g_vt_sub(Sub, SubE);\n\
             };\n\
             enum LE { a };\n\
             void g_vt(L, LE);\n\
             auto inner = [] {\n\
               return [] {\n\
                 struct NL : base_ns::B {};\n\
                 enum NLE { n0 };\n\
                 void g_vt_nested(NL, NLE);\n\
                 return 0;\n\
               }();\n\
             };\n\
             return inner();\n\
           }();\n\
           template<class T> int vt<T*> = [] {\n\
             struct LP : base_ns::B {}; enum LEP { b }; void g_vtp(LP, LEP); return 0;\n\
           }();\n\
           template<class T> int vt_lparam = [](int = [] {\n\
             struct DNL : base_ns::B {}; void g_vt_lparam(DNL); return 0;\n\
           }()) { return 0; }();\n\
         }\n\
         namespace da_ns {\n\
           template<class T> void f(int = [] {\n\
             struct L : base_ns::B {}; enum LE { a }; void g_da(L, LE);\n\
             return [] {\n\
               struct NL : base_ns::B {}; enum NLE { b }; void g_da_nested(NL, NLE); return 0;\n\
             }();\n\
           }());\n\
         }\n",
    );

    for (fn_name, idx, ns) in [
        ("g_vt", 0, "vt_ns"),
        ("g_vt", 1, "vt_ns"),
        ("g_vt_sub", 0, "vt_ns"),
        ("g_vt_sub", 1, "vt_ns"),
        ("g_vt_nested", 0, "vt_ns"),
        ("g_vt_nested", 1, "vt_ns"),
        ("g_vtp", 0, "vt_ns"),
        ("g_vtp", 1, "vt_ns"),
        ("g_vt_lparam", 0, "vt_ns"),
        ("g_da", 0, "da_ns"),
        ("g_da", 1, "da_ns"),
        ("g_da_nested", 0, "da_ns"),
        ("g_da_nested", 1, "da_ns"),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(&[ns]), vec![], vec![]), "{fn_name}[{idx}]");
    }

    // Querying every pattern closure record directly yields namespace-only.
    let vt_closures: Vec<_> = u
        .ast
        .decls
        .ids()
        .filter(|&d| {
            u.ast.closure_lambda(d).is_some()
                && u.ast.innermost_namespace(d).is_some_and(|ns| u.name(ns) == "vt_ns")
        })
        .collect();
    assert!(!vt_closures.is_empty(), "expected pattern closures in vt_ns");
    for c in vt_closures {
        let ty = u.ast.decls.get(c).ty().expect("closure type");
        let s = associated_entities_with_bringers(&u.ast, ty);
        assert_eq!(u.format_assoc(&s), (strs(&["vt_ns"]), vec![], vec![]), "closure {c:?}");
    }

    // Per-namespace bringers name the local class / local enum directly.
    let vt_l = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_vt", 0));
    assert_eq!(u.assoc_bringers(&vt_l), vec![("vt_ns".to_owned(), strs(&["L"]))]);
    let vt_e = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_vt", 1));
    assert_eq!(u.assoc_bringers(&vt_e), vec![("vt_ns".to_owned(), strs(&["LE"]))]);
    let da_l = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_da", 0));
    assert_eq!(u.assoc_bringers(&da_l), vec![("da_ns".to_owned(), strs(&["L"]))]);

    // Concrete-only mode (`add_type_associated_concrete`) adds nothing for templated lambda locals.
    for fn_name in ["g_vt", "g_da"] {
        let mut concrete = AssocSet::with_bringers();
        add_type_associated_concrete(
            &u.ast,
            u.fn_param_type(fn_name, 0),
            &mut concrete,
            0,
            &|| std_meta(&u.ast),
        );
        assert!(
            concrete.namespaces.is_empty()
                && concrete.classes.is_empty()
                && concrete.enums.is_empty(),
            "{fn_name} concrete-only must be empty"
        );
    }
}

/// WP-4889 (`[basic.lookup.argdep]/3`): generic lambdas (standalone and
/// nested) and abbreviated function templates (including default-argument
/// lambdas appearing before the first `auto` parameter) contribute only their
/// guaranteed enclosing namespace.
#[test]
fn associated_entities_templated_lambda_locals_generic_and_abbreviated() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace gl_ns {\n\
           auto gl = [](auto x) {\n\
             struct GL : base_ns::B {}; enum GLE { c }; void g_gl(GL, GLE);\n\
             return [] { struct GNL : base_ns::B {}; void g_gl_nested(GNL); return 0; }();\n\
           };\n\
           auto gl_da = [](auto x, int = [] {\n\
             struct GDA : base_ns::B {}; void g_gl_da(GDA); return 0;\n\
           }()) { return x; };\n\
           void non_tpl_fn() {\n\
             auto fn_gl = [](auto x) { struct FGL : base_ns::B {}; void g_fn_gl(FGL); return x; };\n\
             (void)fn_gl;\n\
           }\n\
           template<class T> int vt_gl = [](auto x) {\n\
             struct VGL : base_ns::B {}; void g_vt_gl(VGL); return x;\n\
           }(0);\n\
           template<class T> void ft_gl() {\n\
             auto inner_gl = [](auto x) {\n\
               struct FTGL : base_ns::B {}; void g_ft_gl(FTGL); return x;\n\
             };\n\
             (void)inner_gl;\n\
           }\n\
           void abbrev_da(int = [] {\n\
             struct AB : base_ns::B {}; void g_abbrev_da(AB);\n\
             return [] { struct NAB : base_ns::B {}; void g_abbrev_nested(NAB); return 0; }();\n\
           }(), auto x = 0) { (void)x; }\n\
           auto gl_abbrev = [](int = [] {\n\
             struct GAB : base_ns::B {}; void g_gl_abbrev(GAB); return 0;\n\
           }(), auto x = 0) { return x; };\n\
           void abbrev_lparam(int = [](int = [] {\n\
             struct ALP : base_ns::B {}; void g_abbrev_lparam(ALP); return 0;\n\
           }()) { return 0; }(), auto x = 0) { (void)x; }\n\
         }\n",
    );

    for (fn_name, idx) in [
        ("g_gl", 0),
        ("g_gl", 1),
        ("g_gl_nested", 0),
        ("g_gl_da", 0),
        ("g_fn_gl", 0),
        ("g_vt_gl", 0),
        ("g_ft_gl", 0),
        ("g_abbrev_da", 0),
        ("g_abbrev_nested", 0),
        ("g_gl_abbrev", 0),
        ("g_abbrev_lparam", 0),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(&["gl_ns"]), vec![], vec![]), "{fn_name}[{idx}]");
    }
}

/// WP-4889 (`[basic.lookup.argdep]/3`, `[namespace.def]/7`): lambdas in
/// template-parameter defaults, alias templates, requires-clauses, concepts,
/// class-template NSDMIs/static data member initializers, and inline namespace
/// chains contribute only their guaranteed enclosing namespace(s).
#[test]
fn associated_entities_templated_lambda_locals_tparam_alias_ct_and_inline_ns() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace tp_ns {\n\
           template<class T, int N = [] {\n\
             struct L : base_ns::B {}; enum LE { a }; void g_tp(L, LE); return 0;\n\
           }()> struct S {};\n\
         }\n\
         namespace alias_ns {\n\
           template<class T> using A = decltype([] {\n\
             struct L : base_ns::B {}; enum LE { a }; void g_alias(L, LE); return 0;\n\
           }());\n\
         }\n\
         namespace req_ns {\n\
           template<class T>\n\
           requires ([] { struct L : base_ns::B {}; void g_req(L); return true; }())\n\
           void f_req() {}\n\
           template<class T>\n\
           concept C = [] { struct LC : base_ns::B {}; void g_concept(LC); return true; }();\n\
         }\n\
         namespace ct_ns {\n\
           template<class T> struct CT {\n\
             int nsdmi = [] {\n\
               struct L : base_ns::B {}; enum LE { a }; void g_nsdmi(L, LE); return 0;\n\
             }();\n\
             static inline int sm = [] {\n\
               struct SL : base_ns::B {}; enum SLE { b }; void g_sm(SL, SLE); return 0;\n\
             }();\n\
             static int ool;\n\
           };\n\
           template<class T> int CT<T>::ool = [] {\n\
             struct OL : base_ns::B {}; enum OLE { c }; void g_ool(OL, OLE); return 0;\n\
           }();\n\
         }\n\
         namespace legacy { inline namespace v1 { extern \"C++\" {\n\
           template<class T> int vt_inl = [] {\n\
             struct L : base_ns::B {}; enum LE { a }; void g_inl_vt(L, LE); return 0;\n\
           }();\n\
           template<class T> void f_inl(int = [] {\n\
             struct LD : base_ns::B {}; void g_inl_da(LD); return 0;\n\
           }());\n\
         } } }\n",
    );

    for (fn_name, idx, expected_ns) in [
        ("g_tp", 0, &["tp_ns"][..]),
        ("g_tp", 1, &["tp_ns"]),
        ("g_alias", 0, &["alias_ns"]),
        ("g_alias", 1, &["alias_ns"]),
        ("g_req", 0, &["req_ns"]),
        ("g_concept", 0, &["req_ns"]),
        ("g_nsdmi", 0, &["ct_ns"]),
        ("g_nsdmi", 1, &["ct_ns"]),
        ("g_sm", 0, &["ct_ns"]),
        ("g_sm", 1, &["ct_ns"]),
        ("g_ool", 0, &["ct_ns"]),
        ("g_ool", 1, &["ct_ns"]),
        ("g_inl_vt", 0, &["legacy", "v1"]),
        ("g_inl_vt", 1, &["legacy", "v1"]),
        ("g_inl_da", 0, &["legacy", "v1"]),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s), (strs(expected_ns), vec![], vec![]), "{fn_name}[{idx}]");
    }
}

/// WP-4889 (`[basic.lookup.argdep]/3`): concrete non-template lambdas (in
/// variable initializers, nested lambdas, function default arguments, and
/// standalone generic lambda closure types) must retain their full concrete
/// associated sets.
#[test]
fn associated_entities_lambda_locals_non_template_controls() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace v_ns {\n\
           int v = [] {\n\
             struct L : base_ns::B {};\n\
             enum LE { a };\n\
             void g_v(L, LE);\n\
             return [] {\n\
               struct NL : base_ns::B {};\n\
               void g_v_nested(NL);\n\
               return 0;\n\
             }();\n\
           }();\n\
           auto gl_ctrl = [](auto x) { return x; };\n\
           void g_gl_closure(decltype(gl_ctrl));\n\
         }\n\
         namespace da_ctrl_ns {\n\
           void f(int = [] {\n\
             struct L : base_ns::B {};\n\
             enum LE { a };\n\
             void g_da_ctrl(L, LE);\n\
             return 0;\n\
           }());\n\
         }\n",
    );

    let gv0 = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_v", 0));
    assert_eq!(u.format_assoc(&gv0), (strs(&["base_ns", "v_ns"]), strs(&["B", "L"]), vec![]));
    let gv1 = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_v", 1));
    assert_eq!(u.format_assoc(&gv1), (strs(&["v_ns"]), vec![], strs(&["LE"])));
    let gv_nested = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_v_nested", 0));
    assert_eq!(
        u.format_assoc(&gv_nested),
        (strs(&["base_ns", "v_ns"]), strs(&["B", "NL"]), vec![])
    );

    let gda0 = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_da_ctrl", 0));
    assert_eq!(
        u.format_assoc(&gda0),
        (strs(&["base_ns", "da_ctrl_ns"]), strs(&["B", "L"]), vec![])
    );
    let gda1 = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_da_ctrl", 1));
    assert_eq!(u.format_assoc(&gda1), (strs(&["da_ctrl_ns"]), vec![], strs(&["LE"])));

    let gl_cl = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_gl_closure", 0));
    assert_eq!(gl_cl.namespaces.len(), 1);
    assert_eq!(u.name(gl_cl.namespaces[0]), "v_ns");
    assert_eq!(gl_cl.classes.len(), 1);
    assert!(u.ast.closure_lambda(gl_cl.classes[0]).is_some());
}

/// WP-4889 (`[basic.lookup.argdep]/3`): concrete template instantiations,
/// explicit specializations, and never-dependent substituted closures must
/// retain their full concrete associated sets.
#[test]
fn associated_entities_lambda_locals_concrete_instantiations() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace inst_ns {\n\
           template<class T> auto vt_ret = [] { struct L : base_ns::B {}; return L{}; }();\n\
           template<class T> auto vt_ret<T*> = [] { struct LP : base_ns::B {}; return LP{}; }();\n\
           template<> auto vt_ret<char> = [] { struct LX : base_ns::B {}; return LX{}; }();\n\
           void g_vt_inst(decltype(vt_ret<int>));\n\
           void g_vtp_inst(decltype(vt_ret<int*>));\n\
           void g_vt_expl(decltype(vt_ret<char>));\n\
           template<class T> void sink_da(T) {}\n\
           template<class T> void f_da(int = [] {\n\
             struct L : base_ns::B {}; sink_da(L{}); return 0;\n\
           }()) {}\n\
           void trigger_da() { f_da<int>(); }\n\
           template<class T, class U = decltype([] { struct TP : base_ns::B {}; return TP{}; }())>\n\
           struct Holder { using Type = U; };\n\
           void g_tp_inst(Holder<int>::Type);\n\
           template<class T> using AliasRet = decltype([] { struct LA : base_ns::B {}; return LA{}; }());\n\
           void g_alias_inst(AliasRet<int>);\n\
           template<class T> struct NeverDep {\n\
             template<class U> auto m(U) -> decltype([] { struct ND : base_ns::B {}; return ND{}; }());\n\
             template<class U> void mp(U, decltype([] { struct NDP : base_ns::B {}; return NDP{}; }()) = {});\n\
           };\n\
           void g_never_dep(decltype(NeverDep<int>{}.m(0)));\n\
           void g_never_dep_use() { NeverDep<int>{}.mp(0); }\n\
           auto gl_inst = [](auto) { struct GLI : base_ns::B {}; return GLI{}; };\n\
           void g_gl_inst(decltype(gl_inst(0)));\n\
         }\n",
    );

    for (fn_name, local_cls) in [
        ("g_vt_inst", "L"),
        ("g_vtp_inst", "LP"),
        ("g_vt_expl", "LX"),
        ("g_tp_inst", "TP"),
        ("g_alias_inst", "LA"),
        ("g_never_dep", "ND"),
        ("g_gl_inst", "GLI"),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, 0));
        assert_eq!(
            u.format_assoc(&s),
            (strs(&["base_ns", "inst_ns"]), strs(&["B", local_cls]), vec![]),
            "{fn_name}"
        );
    }

    // Never-dependent closure in parameter type of `NeverDep<int>::mp` and
    // instantiated default-argument lambda (`sink_da<L>`) both stay concrete.
    for (name, kind, param_idx, local_cls) in
        [("mp", DeclKind::CXXMethod, 1, "NDP"), ("sink_da", DeclKind::Function, 0, "L")]
    {
        let spec = u
            .ast
            .decls
            .ids()
            .find(|&d| {
                u.ast.decls.get(d).kind() == kind
                    && u.name(d) == name
                    && u.ast.spec_info(d).is_some()
            })
            .unwrap_or_else(|| panic!("missing specialization {name}"));
        let fd = u.ast.decls.function(spec).expect("function data");
        let p = u.ast.lists.at::<DeclId>(fd.params, param_idx).expect("param");
        let ty = u.ast.decls.get(p).ty().expect("param type");
        let s = associated_entities_with_bringers(&u.ast, ty);
        assert_eq!(
            u.format_assoc(&s),
            (strs(&["base_ns", "inst_ns"]), strs(&["B", local_cls]), vec![]),
            "{name}"
        );
    }
}

/// WP-4916 (`[basic.lookup.argdep]/3`, `[namespace.memdef]/3`): local classes,
/// nested local classes, local enums, and lambdas declared inside a friend
/// function defined in a primary class template are templated patterns and
/// contribute only their guaranteed enclosing namespace (including across PCH
/// snapshot round-trips).
#[test]
fn associated_entities_templated_friend_fn_locals_and_enums() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace p_ns {\n\
           template<class T> struct FR2 {\n\
             friend void fr_p(FR2) {\n\
               struct L : base_ns::B {\n\
                 struct Sub : base_ns::B {};\n\
                 enum SubE { s0 };\n\
                 void g_p7b_sub(Sub, SubE);\n\
                 void m() {\n\
                   auto lam = [] {\n\
                     struct LamL : base_ns::B {};\n\
                     void g_p7b_lam(LamL);\n\
                   };\n\
                   (void)lam;\n\
                 }\n\
               };\n\
               enum E { e0 };\n\
               enum class EC { ec0 };\n\
               void g_p7b(L, E, EC);\n\
               auto local_lam = [] {\n\
                 struct LLam : base_ns::B {};\n\
                 void g_p7b_local_lam(LLam);\n\
               };\n\
               (void)local_lam;\n\
             }\n\
           };\n\
         }\n",
    );

    let check = |unit: &Unit, tag: &str| {
        for (fn_name, idx) in [
            ("g_p7b", 0),
            ("g_p7b", 1),
            ("g_p7b", 2),
            ("g_p7b_sub", 0),
            ("g_p7b_sub", 1),
            ("g_p7b_lam", 0),
            ("g_p7b_local_lam", 0),
        ] {
            let s = associated_entities_with_bringers(&unit.ast, unit.fn_param_type(fn_name, idx));
            assert_eq!(
                unit.format_assoc(&s),
                (strs(&["p_ns"]), vec![], vec![]),
                "{tag}: {fn_name}[{idx}]"
            );
        }

        for (fn_name, idx, expected_bringers) in [
            ("g_p7b", 0, &["L"][..]),
            ("g_p7b", 1, &["E"]),
            ("g_p7b", 2, &["EC"]),
            ("g_p7b_sub", 0, &["L", "Sub"]),
        ] {
            let s = associated_entities_with_bringers(&unit.ast, unit.fn_param_type(fn_name, idx));
            assert_eq!(
                unit.assoc_bringers(&s),
                vec![("p_ns".to_owned(), strs(expected_bringers))],
                "{tag}: {fn_name}[{idx}] bringers"
            );
        }

        for (fn_name, idx) in [("g_p7b", 0), ("g_p7b", 1), ("g_p7b_sub", 0)] {
            let mut concrete = AssocSet::with_bringers();
            add_type_associated_concrete(
                &unit.ast,
                unit.fn_param_type(fn_name, idx),
                &mut concrete,
                0,
                &|| std_meta(&unit.ast),
            );
            assert!(
                concrete.namespaces.is_empty()
                    && concrete.classes.is_empty()
                    && concrete.enums.is_empty(),
                "{tag}: {fn_name}[{idx}] concrete-only must be empty"
            );
        }
    };

    check(&u, "direct");
    let bytes = kiln_snap::to_bytes(&u.ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("snapshot decodes");
    check(&Unit { ast: restored, i: Arc::clone(&u.i) }, "pch-snapshot");
}

/// WP-4916 (`[basic.lookup.argdep]/3`, `[namespace.memdef]/3`): local classes
/// and enums inside friend functions defined in nested classes of class
/// templates, class template partial specializations, member class templates,
/// friend function templates, prior-declared friend definitions, constrained
/// non-template friends, and inline-namespace chains are templated patterns
/// and contribute only their guaranteed enclosing namespace(s).
#[test]
fn associated_entities_templated_friend_fn_nested_ps_ft_and_inline_ns() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace nested_ns {\n\
           template<class T> struct Outer {\n\
             struct Inner {\n\
               friend void fr_inner(Inner) {\n\
                 struct L : base_ns::B {}; enum E { a }; void g_inner(L, E);\n\
               }\n\
             };\n\
           };\n\
         }\n\
         namespace ps_ns {\n\
           template<class T> struct PS {};\n\
           template<class T> struct PS<T*> {\n\
             friend void fr_ps(PS) {\n\
               struct L : base_ns::B {}; enum E { a }; void g_ps(L, E);\n\
             }\n\
           };\n\
         }\n\
         namespace host_ns {\n\
           struct Host {\n\
             template<class T> struct FR {\n\
               friend void fr_host(FR) { struct L : base_ns::B {}; void g_host(L); }\n\
             };\n\
           };\n\
         }\n\
         namespace ft_ns {\n\
           template<class T> struct FR3 {\n\
             template<class U> friend void fr_t(FR3, U) {\n\
               struct L : base_ns::B {}; enum E { a }; void g_fr_t(L, E);\n\
             }\n\
           };\n\
           struct Plain {\n\
             template<class U> friend void fr_pt(Plain, U) {\n\
               struct L : base_ns::B {}; enum E { a }; void g_fr_pt(L, E);\n\
             }\n\
           };\n\
         }\n\
         namespace redecl_ns {\n\
           void fr_prior();\n\
           template<class T> struct FRPrior {\n\
             friend void fr_prior() { struct L : base_ns::B {}; void g_prior(L); }\n\
           };\n\
           template<class T> struct FRReq {\n\
             friend void fr_req(FRReq) requires (sizeof(T) > 0) {\n\
               struct L : base_ns::B {}; void g_fr_req(L);\n\
             }\n\
           };\n\
         }\n\
         namespace legacy { inline namespace v1 { extern \"C++\" {\n\
           template<class T> struct FRInl {\n\
             friend void fr_inl(FRInl) {\n\
               struct L : base_ns::B {}; enum E { a }; void g_inl(L, E);\n\
             }\n\
           };\n\
         } } }\n",
    );

    let check = |unit: &Unit, tag: &str| {
        for (fn_name, idx, expected_ns) in [
            ("g_inner", 0, &["nested_ns"][..]),
            ("g_inner", 1, &["nested_ns"]),
            ("g_ps", 0, &["ps_ns"]),
            ("g_ps", 1, &["ps_ns"]),
            ("g_host", 0, &["host_ns"]),
            ("g_fr_t", 0, &["ft_ns"]),
            ("g_fr_t", 1, &["ft_ns"]),
            ("g_fr_pt", 0, &["ft_ns"]),
            ("g_fr_pt", 1, &["ft_ns"]),
            ("g_prior", 0, &["redecl_ns"]),
            ("g_fr_req", 0, &["redecl_ns"]),
            ("g_inl", 0, &["legacy", "v1"]),
            ("g_inl", 1, &["legacy", "v1"]),
        ] {
            let s = associated_entities_with_bringers(&unit.ast, unit.fn_param_type(fn_name, idx));
            assert_eq!(
                unit.format_assoc(&s),
                (strs(expected_ns), vec![], vec![]),
                "{tag}: {fn_name}[{idx}]"
            );
        }
    };

    check(&u, "direct");
    let bytes = kiln_snap::to_bytes(&u.ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("snapshot decodes");
    check(&Unit { ast: restored, i: Arc::clone(&u.i) }, "pch-snapshot");
}

/// WP-4916 (`[basic.lookup.argdep]/3`): friends of non-template classes,
/// namespace-scope definitions of befriended functions, friend-declared
/// namespace classes, explicit class template specializations, and explicit
/// member-class specializations retain their full concrete associated sets.
#[test]
fn associated_entities_friend_fn_locals_non_template_and_explicit_controls() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace ctrl_ns {\n\
           struct Plain {\n\
             friend void fr_plain(Plain) {\n\
               struct L : base_ns::B {};\n\
               enum E { e0 };\n\
               enum class EC { ec0 };\n\
               void g_plain(L, E, EC);\n\
               auto lam = [] { struct LLam : base_ns::B {}; void g_plain_lam(LLam); };\n\
               (void)lam;\n\
             }\n\
           };\n\
           template<class T> struct FRFwd { friend void fr_ns_def(); };\n\
           void fr_ns_def() { struct L : base_ns::B {}; void g_ns_def(L); }\n\
           template<class T> struct FRTag { friend struct F; };\n\
           struct F : base_ns::B {};\n\
           void g_ftag(F);\n\
           template<class T> struct FRSpec {\n\
             friend void fr_es(FRSpec) { struct L : base_ns::B {}; void g_es_pat(L); }\n\
           };\n\
           template<> struct FRSpec<double> {\n\
             friend void fr_es(FRSpec) { struct L : base_ns::B {}; void g_es_concrete(L); }\n\
           };\n\
           template<class T> struct OuterSpec { struct Inner; };\n\
           template<> struct OuterSpec<double>::Inner {\n\
             friend void fr_ems(Inner) { struct L : base_ns::B {}; void g_ems_concrete(L); }\n\
           };\n\
         }\n",
    );

    for (fn_name, cls) in [
        ("g_plain", "L"),
        ("g_plain_lam", "LLam"),
        ("g_ns_def", "L"),
        ("g_ftag", "F"),
        ("g_es_concrete", "L"),
        ("g_ems_concrete", "L"),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, 0));
        assert_eq!(
            u.format_assoc(&s),
            (strs(&["base_ns", "ctrl_ns"]), strs(&["B", cls]), vec![]),
            "{fn_name}"
        );
    }
    let g_plain_e = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_plain", 1));
    assert_eq!(u.format_assoc(&g_plain_e), (strs(&["ctrl_ns"]), vec![], strs(&["E"])));
    let g_plain_ec = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_plain", 2));
    assert_eq!(u.format_assoc(&g_plain_ec), (strs(&["ctrl_ns"]), vec![], strs(&["EC"])));
    let g_es_pat = associated_entities_with_bringers(&u.ast, u.fn_param_type("g_es_pat", 0));
    assert_eq!(u.format_assoc(&g_es_pat), (strs(&["ctrl_ns"]), vec![], vec![]));
}

/// WP-4916 (`[basic.lookup.argdep]/3`): instantiated concrete friend functions
/// and friend function templates (from primary class templates, nested classes
/// inside class templates, partial specializations, and non-template classes)
/// retain their full concrete associated sets while the uninstantiated pattern
/// declarations in the same unit remain guaranteed-only (including across PCH
/// snapshot round-trips).
#[test]
fn associated_entities_friend_fn_locals_concrete_instantiations() {
    let u = parse(
        "namespace base_ns { struct B {}; }\n\
         namespace inst_ns {\n\
           template<class T, class E> void sink_p(T, E) {}\n\
           template<class T> struct FR2 { friend void fr_p(FR2) {\n\
             struct L : base_ns::B {}; enum E { e0 }; void g_pat_p(L, E); sink_p(L{}, E{});\n\
           } };\n\
           template<class T, class E> void sink_inner(T, E) {}\n\
           template<class T> struct Outer { struct Inner { friend void fr_inner(Inner) {\n\
             struct L : base_ns::B {}; enum E { e0 }; void g_pat_inner(L, E); sink_inner(L{}, E{});\n\
           } }; };\n\
           template<class T, class E> void sink_ps(T, E) {}\n\
           template<class T> struct PS {};\n\
           template<class T> struct PS<T*> { friend void fr_ps(PS) {\n\
             struct L : base_ns::B {}; enum E { e0 }; void g_pat_ps(L, E); sink_ps(L{}, E{});\n\
           } };\n\
           template<class T, class E> void sink_fr_t(T, E) {}\n\
           template<class T> struct FR3 { template<class U> friend void fr_t(FR3, U) {\n\
             struct L : base_ns::B {}; enum E { e0 }; void g_pat_fr_t(L, E); sink_fr_t(L{}, E{});\n\
           } };\n\
           template<class T, class E> void sink_fr_pt(T, E) {}\n\
           struct PlainT { template<class U> friend void fr_pt(PlainT, U) {\n\
             struct L : base_ns::B {}; enum E { e0 }; void g_pat_fr_pt(L, E); sink_fr_pt(L{}, E{});\n\
           } };\n\
           void trigger() {\n\
             FR2<int> x; fr_p(x); Outer<int>::Inner inner; fr_inner(inner);\n\
             PS<int*> ps; fr_ps(ps); FR3<int> fr3; fr_t(fr3, 0); PlainT pt; fr_pt(pt, 0);\n\
           }\n\
         }\n",
    );

    let check = |unit: &Unit, tag: &str| {
        for (pat_fn, sink_fn) in [
            ("g_pat_p", "sink_p"),
            ("g_pat_inner", "sink_inner"),
            ("g_pat_ps", "sink_ps"),
            ("g_pat_fr_t", "sink_fr_t"),
            ("g_pat_fr_pt", "sink_fr_pt"),
        ] {
            for idx in 0..=1 {
                let pat =
                    associated_entities_with_bringers(&unit.ast, unit.fn_param_type(pat_fn, idx));
                assert_eq!(
                    unit.format_assoc(&pat),
                    (strs(&["inst_ns"]), vec![], vec![]),
                    "{tag}: pattern {pat_fn}[{idx}]"
                );
            }
            let spec = unit
                .ast
                .decls
                .ids()
                .find(|&d| {
                    unit.ast.decls.get(d).kind() == DeclKind::Function
                        && unit.name(d) == sink_fn
                        && unit.ast.spec_info(d).is_some()
                })
                .unwrap_or_else(|| panic!("{tag}: missing specialization {sink_fn}"));
            let fd = unit.ast.decls.function(spec).expect("function data");
            let p_ty = |i| {
                let p = unit.ast.lists.at::<DeclId>(fd.params, i).expect("param");
                unit.ast.decls.get(p).ty().expect("param ty")
            };
            let inst_l = associated_entities_with_bringers(&unit.ast, p_ty(0));
            assert_eq!(
                unit.format_assoc(&inst_l),
                (strs(&["base_ns", "inst_ns"]), strs(&["B", "L"]), vec![]),
                "{tag}: instantiated {sink_fn}[0]"
            );
            let inst_e = associated_entities_with_bringers(&unit.ast, p_ty(1));
            assert_eq!(
                unit.format_assoc(&inst_e),
                (strs(&["inst_ns"]), vec![], strs(&["E"])),
                "{tag}: instantiated {sink_fn}[1]"
            );
        }
    };

    check(&u, "direct");
    let bytes = kiln_snap::to_bytes(&u.ast);
    let restored = kiln_snap::from_bytes::<Ast>(&bytes).expect("snapshot decodes");
    check(&Unit { ast: restored, i: Arc::clone(&u.i) }, "pch-snapshot");
}

/// Sema ADL compatibility guard (WP-4808): matches clang 19/22 on an
/// overload-set argument containing a function template whose parameter is a
/// dependent template-id (`bar(foo)` must not find `legacy::bar` through
/// `ErrorOr<T>`).
#[test]
fn sema_adl_keeps_clang_compat_for_dependent_fn_template_overload_arg() {
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let src = "namespace legacy {\n\
                 template<class T> struct ErrorOr {};\n\
                 void bar(void (*)(ErrorOr<int>)) {}\n\
               }\n\
               template<class T> void foo(legacy::ErrorOr<T>);\n\
               void test() { bar(foo); }\n";
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { std: Std::Cxx20, ..ParseOptions::default() };
    let _ = parse_file(&sm, &i, file, &engine, target, &opts);
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(
        !errors.is_empty(),
        "bar(foo) must remain ill-formed in sema ADL (matching clang 19/22)"
    );
}

/// WP-4851 ([namespace.def]/7, [basic.lookup.argdep]/3): a dependent
/// template-id inside an inline namespace (single, nested, C++20 compact
/// `outer::inline a::inline b`, reopened, or global) associates every
/// enclosing namespace up the inline chain with the class template as bringer,
/// stops at the first non-inline enclosing namespace, and matches the
/// namespaces and bringers of a concrete specialization.
#[test]
fn associated_entities_dependent_inline_namespace_chains() {
    let u = parse(
        "namespace legacy {\n\
           inline namespace v1 { template<class T> struct Box {}; }\n\
           template<class T> bool operator==(const v1::Box<T>&, int);\n\
           bool eq_concrete(const v1::Box<int>&, int);\n\
         }\n\
         namespace outer {\n\
           inline namespace a {\n\
             inline namespace b { template<class T> struct NBox {}; }\n\
           }\n\
           template<class T> bool eq_ab(const a::b::NBox<T>&, int);\n\
           bool eq_ab_conc(const a::b::NBox<int>&, int);\n\
         }\n\
         namespace outer2::inline a2::inline b2 { template<class T> struct NBox2 {}; }\n\
         namespace r_out { inline namespace r_v1 {} }\n\
         namespace r_out { inline namespace r_v1 { template<class T> struct RBox {}; } }\n\
         inline namespace g_v1 { template<class T> struct GBox {}; }\n\
         namespace non_inl {\n\
           namespace inner { inline namespace v1 { template<class T> struct SBox {}; } }\n\
         }\n\
         namespace u_ns { using legacy::v1::Box; }\n\
         template<class T>\n\
         void f_inline_chains(\n\
           const outer2::a2::b2::NBox2<T>&,\n\
           const r_out::r_v1::RBox<T>&,\n\
           const g_v1::GBox<T>&,\n\
           const non_inl::inner::v1::SBox<T>&,\n\
           const u_ns::Box<T>&\n\
         );\n",
    );

    let check_ns = |ty: QualType, ns: &[&str], bringer: &str| {
        let s = associated_entities_with_bringers(&u.ast, ty);
        assert_eq!(u.format_assoc(&s), (strs(ns), vec![], vec![]));
        let exp: Vec<_> = ns.iter().map(|&n| (n.to_owned(), strs(&[bringer]))).collect();
        assert_eq!(u.assoc_bringers(&s), exp);
        s
    };

    let s_dep = check_ns(u.fn_param_type("operator==", 0), &["legacy", "v1"], "Box");
    let s_conc = associated_entities_with_bringers(&u.ast, u.fn_param_type("eq_concrete", 0));
    assert_eq!(s_dep.namespaces, s_conc.namespaces);
    assert_eq!(u.assoc_bringers(&s_dep), u.assoc_bringers(&s_conc));

    let s_ab = check_ns(u.fn_param_type("eq_ab", 0), &["a", "b", "outer"], "NBox");
    let s_ab_conc = associated_entities_with_bringers(&u.ast, u.fn_param_type("eq_ab_conc", 0));
    assert_eq!(s_ab.namespaces, s_ab_conc.namespaces);
    assert_eq!(u.assoc_bringers(&s_ab), u.assoc_bringers(&s_ab_conc));

    check_ns(u.fn_param_type("f_inline_chains", 0), &["a2", "b2", "outer2"], "NBox2");
    check_ns(u.fn_param_type("f_inline_chains", 1), &["r_out", "r_v1"], "RBox");
    check_ns(u.fn_param_type("f_inline_chains", 2), &["::", "g_v1"], "GBox");
    check_ns(u.fn_param_type("f_inline_chains", 3), &["inner", "v1"], "SBox");
    check_ns(u.fn_param_type("f_inline_chains", 4), &["legacy", "v1"], "Box");
}

/// WP-4851 ([namespace.def]/7, [basic.lookup.argdep]/3): inline namespaces
/// wrapped inside `extern "C++"` or module `export { ... }` blocks walk upward
/// past the transparent wrapper to associate their enclosing namespace chain.
#[test]
fn associated_entities_inline_namespace_linkage_and_export_wrappers() {
    let u = parse(
        "namespace ext_out {\n\
           extern \"C++\" {\n\
             inline namespace ev1 {\n\
               extern \"C++\" {\n\
                 inline namespace ev2 { template<class T> struct EBox {}; }\n\
               }\n\
             }\n\
           }\n\
         }\n\
         template<class T> void f_ext(const ext_out::ev1::ev2::EBox<T>&);\n\
         void f_ext_conc(const ext_out::ev1::ev2::EBox<int>&);\n",
    );
    let s_ext = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_ext", 0));
    let s_ext_conc = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_ext_conc", 0));
    assert_eq!(u.format_assoc(&s_ext), (strs(&["ev1", "ev2", "ext_out"]), vec![], vec![]));
    assert_eq!(
        u.assoc_bringers(&s_ext),
        vec![
            ("ev1".to_owned(), strs(&["EBox"])),
            ("ev2".to_owned(), strs(&["EBox"])),
            ("ext_out".to_owned(), strs(&["EBox"])),
        ]
    );
    assert_eq!(s_ext.namespaces, s_ext_conc.namespaces);
    assert_eq!(u.assoc_bringers(&s_ext), u.assoc_bringers(&s_ext_conc));

    let um = parse(
        "export module wp4851_mod;\n\
         namespace mod_out {\n\
           export {\n\
             inline namespace mv1 { template<class T> struct MBox {}; }\n\
           }\n\
         }\n\
         template<class T> void f_mod(const mod_out::mv1::MBox<T>&);\n\
         void f_mod_conc(const mod_out::mv1::MBox<int>&);\n",
    );
    let s_mod = associated_entities_with_bringers(&um.ast, um.fn_param_type("f_mod", 0));
    let s_mod_conc = associated_entities_with_bringers(&um.ast, um.fn_param_type("f_mod_conc", 0));
    assert_eq!(um.format_assoc(&s_mod), (strs(&["mod_out", "mv1"]), vec![], vec![]));
    assert_eq!(
        um.assoc_bringers(&s_mod),
        vec![("mod_out".to_owned(), strs(&["MBox"])), ("mv1".to_owned(), strs(&["MBox"]))]
    );
    assert_eq!(s_mod.namespaces, s_mod_conc.namespaces);
    assert_eq!(um.assoc_bringers(&s_mod), um.assoc_bringers(&s_mod_conc));
}

/// WP-4851 ([basic.lookup.argdep]/3.2, [namespace.def]/7): nested dependent
/// template-id arguments (plain, inline, nested inline, compound wrappers,
/// defaulted concrete args) contribute all guaranteed entities and match their
/// concrete specializations, while pack expansions, `TTP<Box<T>>`, `T`, and
/// `typename T::Inner` contribute nothing.
#[test]
fn associated_entities_dependent_template_args_and_controls() {
    let u = parse(
        "namespace legacy { inline namespace v1 { template<class T> struct Box {}; } }\n\
         namespace outer {\n\
           inline namespace a {\n\
             inline namespace b { template<class T> struct NBox {}; }\n\
           }\n\
         }\n\
         namespace def_ns { struct DefTag {}; }\n\
         namespace plain_ns {\n\
           template<class T> struct PBox {};\n\
           template<class T, class U = def_ns::DefTag> struct DBox {};\n\
         }\n\
         namespace other {\n\
           template<class X> struct W {};\n\
           template<class... Xs> struct WPack {};\n\
         }\n\
         template<class T, template<class> class TTP, class... Ts>\n\
         void f_args(\n\
           const other::W<plain_ns::PBox<T>>&,\n\
           const other::W<legacy::v1::Box<T>>&,\n\
           const other::W<outer::a::b::NBox<T>>&,\n\
           const other::W<other::W<legacy::v1::Box<T>>>&,\n\
           const other::W<void(*)(legacy::v1::Box<T>)>&,\n\
           const other::W<plain_ns::DBox<T>>&,\n\
           const other::WPack<plain_ns::PBox<Ts>...>&,\n\
           const TTP<plain_ns::PBox<T>>&,\n\
           T, typename T::Inner,\n\
           const other::W<plain_ns::PBox<int>>&,\n\
           const other::W<legacy::v1::Box<int>>&,\n\
           const other::W<plain_ns::DBox<int>>&\n\
         );\n",
    );

    let check = |idx: usize, ns: &[&str], cls: &[&str], bringers: &[(&str, &[&str])]| {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_args", idx));
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "param {idx} assoc");
        let exp: Vec<_> = bringers.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(u.assoc_bringers(&s), exp, "param {idx} bringers");
        s
    };

    let s_pbox =
        check(0, &["other", "plain_ns"], &[], &[("other", &["W"]), ("plain_ns", &["PBox"])]);
    let b_v1 = &[("legacy", &["Box"][..]), ("other", &["W"][..]), ("v1", &["Box"][..])];
    let s_v1 = check(1, &["legacy", "other", "v1"], &[], b_v1);
    check(
        2,
        &["a", "b", "other", "outer"],
        &[],
        &[("a", &["NBox"]), ("b", &["NBox"]), ("other", &["W"]), ("outer", &["NBox"])],
    );
    check(3, &["legacy", "other", "v1"], &[], b_v1);
    check(4, &["legacy", "other", "v1"], &[], b_v1);
    let s_def = check(
        5,
        &["def_ns", "other", "plain_ns"],
        &["DefTag"],
        &[("def_ns", &["DefTag"]), ("other", &["W"]), ("plain_ns", &["DBox"])],
    );
    check(6, &["other"], &[], &[("other", &["WPack"])]);
    for idx in [7, 8, 9] {
        check(idx, &[], &[], &[]);
    }

    for (dep, conc_idx) in [(&s_pbox, 10), (&s_v1, 11), (&s_def, 12)] {
        let s_conc = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_args", conc_idx));
        assert_eq!(dep.namespaces, s_conc.namespaces);
        assert_eq!(u.assoc_bringers(dep), u.assoc_bringers(&s_conc));
    }
}

/// WP-4851 ([basic.lookup.argdep]/3.3, C++23 /3.2; [namespace.def]/7):
/// expanded and variadic alias templates in dependent arguments contribute only
/// the aliased type's guaranteed entities (never `alias_ns`, dropped args, or
/// pack expansions).
#[test]
fn associated_entities_dependent_alias_template_args() {
    let u = parse(
        "namespace legacy {\n\
           inline namespace v1 {\n\
             template<class T> struct Box {};\n\
             template<class... Xs> struct Tuple {};\n\
           }\n\
         }\n\
         namespace extra_ns { struct Tag {}; }\n\
         namespace plain_ns { template<class T> struct PBox {}; }\n\
         namespace other {\n\
           template<class X> struct W {};\n\
           template<class... Xs> struct WPack {};\n\
         }\n\
         namespace alias_ns {\n\
           template<class X> using BoxAlias = plain_ns::PBox<X>;\n\
           template<class X> using InlBoxAlias = legacy::v1::Box<X>;\n\
           template<class X> using DepAlias = typename X::Inner;\n\
           template<class X> using IdAlias = X;\n\
           template<class... Xs> using TupleAlias = legacy::v1::Tuple<Xs...>;\n\
           template<class... Xs> using TagTupleAlias = legacy::v1::Tuple<extra_ns::Tag, Xs...>;\n\
           template<class A, class... Xs> using DropHeadAlias = legacy::v1::Tuple<int, Xs...>;\n\
           template<class... Xs> using PackWrapAlias = other::WPack<legacy::v1::Box<Xs>...>;\n\
           template<class A, class... Xs> using IdHeadAlias = A;\n\
           template<class A, class... Xs> using DepHeadAlias = typename A::Inner;\n\
         }\n\
         template<class T, class... Ts>\n\
         void f_aliases(\n\
           const other::W<alias_ns::BoxAlias<T>>&,\n\
           const other::W<alias_ns::InlBoxAlias<T>>&,\n\
           const alias_ns::TupleAlias<Ts...>&,\n\
           const other::W<alias_ns::TupleAlias<Ts..., plain_ns::PBox<T>>>&,\n\
           const alias_ns::TagTupleAlias<Ts...>&,\n\
           const alias_ns::DropHeadAlias<plain_ns::PBox<T>, Ts...>&,\n\
           const alias_ns::PackWrapAlias<Ts...>&,\n\
           const other::W<alias_ns::DepAlias<T>>&,\n\
           const other::W<alias_ns::IdAlias<T>>&,\n\
           const alias_ns::IdHeadAlias<T, Ts...>&,\n\
           const alias_ns::DepHeadAlias<T, Ts...>&\n\
         );\n",
    );

    let check = |idx: usize, ns: &[&str], cls: &[&str], bringers: &[(&str, &[&str])]| {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_aliases", idx));
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "alias param {idx} assoc");
        let exp: Vec<_> = bringers.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(u.assoc_bringers(&s), exp, "alias param {idx} bringers");
    };

    check(0, &["other", "plain_ns"], &[], &[("other", &["W"]), ("plain_ns", &["PBox"])]);
    check(
        1,
        &["legacy", "other", "v1"],
        &[],
        &[("legacy", &["Box"]), ("other", &["W"]), ("v1", &["Box"])],
    );
    check(2, &["legacy", "v1"], &[], &[("legacy", &["Tuple"]), ("v1", &["Tuple"])]);
    check(
        3,
        &["legacy", "other", "plain_ns", "v1"],
        &[],
        &[("legacy", &["Tuple"]), ("other", &["W"]), ("plain_ns", &["PBox"]), ("v1", &["Tuple"])],
    );
    check(
        4,
        &["extra_ns", "legacy", "v1"],
        &["Tag"],
        &[("extra_ns", &["Tag"]), ("legacy", &["Tuple"]), ("v1", &["Tuple"])],
    );
    check(5, &["legacy", "v1"], &[], &[("legacy", &["Tuple"]), ("v1", &["Tuple"])]);
    check(6, &["other"], &[], &[("other", &["WPack"])]);
    check(7, &["other"], &[], &[("other", &["W"])]);
    check(8, &["other"], &[], &[("other", &["W"])]);
    check(9, &[], &[], &[]);
    check(10, &[], &[], &[]);
}

/// WP-4851 (C++26 [basic.lookup.argdep]/3.3, C++23 /3.2;
/// [temp.arg.template]/1): type template template arguments associate both
/// class templates and alias templates (plain, inline-namespace, member,
/// using-declared, and guaranteed dependent member type templates) while
/// excluding conflicting member specializations and unexpanded template
/// template pack expansions, with dependent/concrete agreement.
#[test]
fn associated_entities_dependent_template_template_args() {
    let u = parse(
        "namespace legacy { inline namespace v1 { template<class T> struct Box {}; } }\n\
         namespace plain_ns {\n\
           template<class T> struct PBox {};\n\
           template<class T> struct POuter {\n\
             template<class U> struct PInner {}; template<class U> using PAlias = U;\n\
           };\n\
         }\n\
         namespace spec_ns {\n\
           template<class T> struct Special { template<class U> struct Nested {}; };\n\
           template<> struct Special<int> { template<class U> static constexpr int Nested = 0; };\n\
           template<class T> struct BothType { template<class U> struct Nested {}; };\n\
           template<> struct BothType<int> { template<class U> using Nested = U; };\n\
         }\n\
         namespace host_ns {\n\
           struct Host { template<class T> struct HBox {}; template<class T> using HAlias = T; };\n\
         }\n\
         namespace alias_ns { template<class X> using BoxAlias = plain_ns::PBox<X>; }\n\
         namespace alias_inl { inline namespace av1 { template<class X> using InlAlias = X; } }\n\
         namespace u_ns { using legacy::v1::Box; using alias_ns::BoxAlias; }\n\
         namespace other {\n\
           template<template<class> class TT, class T = int> struct WT {};\n\
           template<template<class> class... TTs> struct WTPack {};\n\
         }\n\
         template<class T, class... Ts, template<class> class... TTs>\n\
         void f_tt(\n\
           const other::WT<plain_ns::PBox, T>&, const other::WT<legacy::v1::Box, T>&,\n\
           const other::WT<host_ns::Host::HBox, T>&, const other::WT<u_ns::Box, T>&,\n\
           const other::WT<plain_ns::POuter<T>::template PInner, T>&,\n\
           const other::WT<plain_ns::POuter<T>::template PAlias, T>&,\n\
           const other::WT<spec_ns::Special<T>::template Nested, T>&,\n\
           const other::WT<spec_ns::BothType<T>::template Nested, T>&,\n\
           const other::WT<alias_ns::BoxAlias, T>&, const other::WT<alias_inl::av1::InlAlias, T>&,\n\
           const other::WT<host_ns::Host::HAlias, T>&, const other::WT<u_ns::BoxAlias, T>&,\n\
           const other::WTPack<TTs...>&, const other::WTPack<plain_ns::POuter<Ts>::template PInner...>&,\n\
           const other::WTPack<legacy::v1::Box, TTs...>&,\n\
           const other::WT<legacy::v1::Box, int>&, const other::WT<alias_ns::BoxAlias, int>&,\n\
           const other::WT<alias_inl::av1::InlAlias, int>&, const other::WT<host_ns::Host::HAlias, int>&\n\
         );\n",
    );

    let check = |idx: usize, ns: &[&str], cls: &[&str], bringers: &[(&str, &[&str])]| {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_tt", idx));
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "tt param {idx} assoc");
        let exp: Vec<_> = bringers.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(u.assoc_bringers(&s), exp, "tt param {idx} bringers");
        s
    };

    check(0, &["other", "plain_ns"], &[], &[("other", &["WT"]), ("plain_ns", &["PBox"])]);
    let b_v1 = &[("legacy", &["Box"][..]), ("other", &["WT"][..]), ("v1", &["Box"][..])];
    let s_tt_v1 = check(1, &["legacy", "other", "v1"], &[], b_v1);
    check(
        2,
        &["host_ns", "other"],
        &["Host"],
        &[("host_ns", &["HBox", "Host"]), ("other", &["WT"])],
    );
    check(3, &["legacy", "other", "v1"], &[], b_v1);
    check(4, &["other", "plain_ns"], &[], &[("other", &["WT"]), ("plain_ns", &["PInner"])]);
    check(5, &["other", "plain_ns"], &[], &[("other", &["WT"]), ("plain_ns", &["PAlias"])]);
    check(6, &["other"], &[], &[("other", &["WT"])]);
    check(7, &["other", "spec_ns"], &[], &[("other", &["WT"]), ("spec_ns", &["Nested"])]);
    let s_alias =
        check(8, &["alias_ns", "other"], &[], &[("alias_ns", &["BoxAlias"]), ("other", &["WT"])]);
    let s_alias_inl = check(
        9,
        &["alias_inl", "av1", "other"],
        &[],
        &[("alias_inl", &["InlAlias"]), ("av1", &["InlAlias"]), ("other", &["WT"])],
    );
    let s_alias_mem = check(
        10,
        &["host_ns", "other"],
        &["Host"],
        &[("host_ns", &["HAlias", "Host"]), ("other", &["WT"])],
    );
    check(11, &["alias_ns", "other"], &[], &[("alias_ns", &["BoxAlias"]), ("other", &["WT"])]);
    check(12, &["other"], &[], &[("other", &["WTPack"])]);
    check(13, &["other"], &[], &[("other", &["WTPack"])]);
    check(
        14,
        &["legacy", "other", "v1"],
        &[],
        &[("legacy", &["Box"]), ("other", &["WTPack"]), ("v1", &["Box"])],
    );

    for (dep, conc_idx) in [(&s_tt_v1, 15), (&s_alias, 16), (&s_alias_inl, 17), (&s_alias_mem, 18)]
    {
        let s_conc = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_tt", conc_idx));
        assert_eq!(dep.namespaces, s_conc.namespaces, "concrete agreement ns idx {conc_idx}");
        assert_eq!(
            u.assoc_bringers(dep),
            u.assoc_bringers(&s_conc),
            "concrete agreement bringers idx {conc_idx}"
        );
    }
}

/// WP-4851 (C++26 [basic.lookup.argdep]/3.3 Note 3, P2841R7): variable
/// template template arguments and concept template arguments do not
/// contribute to the set of associated entities in either dependent queries or
/// concrete specializations.
#[test]
fn associated_entities_p2841_var_and_concept_template_args() {
    let u = parse(
        "namespace plain_ns {\n\
           template<class T> struct POuter {\n\
             template<class U> static constexpr int PVar = 0;\n\
           };\n\
         }\n\
         namespace host_ns {\n\
           struct Host { template<class T> static constexpr int HVar = 0; };\n\
         }\n\
         namespace var_ns { template<class X> constexpr int V = 1; }\n\
         namespace con_ns { template<class X> concept C = true; }\n\
         namespace other {\n\
           template<template<class> auto V, class T = int> struct WVar {};\n\
           template<template<class> concept C, class T = int> struct WCon {};\n\
         }\n\
         template<class T>\n\
         void f_p2841(\n\
           const other::WVar<var_ns::V, T>&,\n\
           const other::WVar<host_ns::Host::HVar, T>&,\n\
           const other::WVar<plain_ns::POuter<T>::template PVar, T>&,\n\
           const other::WCon<con_ns::C, T>&,\n\
           const other::WVar<var_ns::V, int>&,\n\
           const other::WCon<con_ns::C, int>&\n\
         );\n",
    );

    let check = |idx: usize, bringer: &str| {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_p2841", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["other"]), vec![], vec![]), "p2841 param {idx}");
        assert_eq!(
            u.assoc_bringers(&s),
            vec![("other".to_owned(), strs(&[bringer]))],
            "p2841 bringers {idx}"
        );
        s
    };

    let s_var = check(0, "WVar");
    check(1, "WVar");
    check(2, "WVar");
    let s_con = check(3, "WCon");
    for (dep, conc_idx) in [(&s_var, 4), (&s_con, 5)] {
        let s_conc =
            associated_entities_with_bringers(&u.ast, u.fn_param_type("f_p2841", conc_idx));
        assert_eq!(dep.namespaces, s_conc.namespaces, "concrete agreement ns idx {conc_idx}");
        assert_eq!(
            u.assoc_bringers(dep),
            u.assoc_bringers(&s_conc),
            "concrete agreement bringers idx {conc_idx}"
        );
    }
}

/// WP-4926 ([basic.lookup.argdep]/3): top-level pack expansions (function
/// parameter packs) contribute the guaranteed associated entities of their
/// pattern per bound argument across compound wrappers, member pointers, and
/// function-pointer parameter packs, while nested pack expansions inside
/// function types (`int (*)(Box<Ts>...)`, `int(const Box<Ts>&...)`) contribute
/// nothing because an empty pack drops them.
#[test]
fn associated_entities_pack_expansion_parameters_and_compounds() {
    let u = parse(
        "namespace legacy {\n\
           namespace json {\n\
             template<class T> struct Box { T v; };\n\
             template<class... Ts> int only(const Box<Ts> &...bs) { return int(sizeof...(bs)); }\n\
             template<class T> int single(const Box<T> &b) { (void)b; return 0; }\n\
           }\n\
         }\n\
         namespace other { template<class T> struct Other {}; }\n\
         template<class... Ts> void p_lref(const legacy::json::Box<Ts>&...);\n\
         template<class... Ts> void p_rref(legacy::json::Box<Ts>&&...);\n\
         template<class... Ts> void p_ptr(legacy::json::Box<Ts>*...);\n\
         template<class... Ts> void p_val(legacy::json::Box<Ts>...);\n\
         template<class... Ts> void p_cvptr(const volatile legacy::json::Box<Ts>*...);\n\
         template<class... Ts> void p_carr(legacy::json::Box<Ts> (&...)[3]);\n\
         template<class... Ts> void p_iarr(legacy::json::Box<Ts> (*...)[]);\n\
         template<class... Ts, int... Ns> void p_darr(legacy::json::Box<Ts> (&...)[Ns]);\n\
         template<class... Ts> void p_decay_c(legacy::json::Box<Ts> ...arr[3]);\n\
         template<class... Ts, int... Ns> void p_decay_d(legacy::json::Box<Ts> ...arr[Ns]);\n\
         template<class... Ts> void p_fn_param(void (*...fns)(legacy::json::Box<Ts>));\n\
         template<class... Ts> void p_fn_ret(legacy::json::Box<Ts> (*...fns)());\n\
         template<class... Ts> void p_mptr_cls(int (legacy::json::Box<Ts>::*...ptrs));\n\
         template<class... Ts> void p_mptr_both(other::Other<Ts> (legacy::json::Box<Ts>::*...ptrs));\n\
         template<class T, class... Us> void p_fnptr_inner_pack(\n\
           legacy::json::Box<T> (*fn)(other::Other<Us>...)\n\
         );\n\
         template<class... Ts> void p_fnptr_only_pack(int (*)(legacy::json::Box<Ts>...));\n\
         template<class... Ts> struct NestedPack {\n\
           template<class... Us> void p_nested(legacy::json::Box<Ts> (*...fn)(other::Other<Us>...));\n\
         };\n",
    );

    // Exact motivating repro: `only(const Box<Ts>&... bs)` matches `single(const Box<T>& b)`.
    let box_ct = u.one(DeclKind::ClassTemplate, "Box");
    let json_ns = u.one(DeclKind::Namespace, "json");
    let s_only = associated_entities_with_bringers(&u.ast, u.fn_param_type("only", 0));
    let s_single = associated_entities_with_bringers(&u.ast, u.fn_param_type("single", 0));
    assert_eq!(s_only.namespaces, vec![json_ns]);
    assert!(s_only.classes.is_empty() && s_only.enums.is_empty());
    assert_eq!(s_only.bringers_by_namespace(), vec![vec![box_ct]]);
    assert_eq!(s_only.namespaces, s_single.namespaces);
    assert_eq!(s_only.classes, s_single.classes);
    assert_eq!(s_only.enums, s_single.enums);
    assert_eq!(s_only.bringers_by_namespace(), s_single.bringers_by_namespace());

    // Function type `int(const Box<Ts>&...)` itself can specialize to `int()`
    // when `Ts = {}`, so it must NOT contribute `Box` / `json`.
    let only_ft = u.one(DeclKind::FunctionTemplate, "only");
    let only_pat = u.ast.template_info(only_ft).and_then(|i| i.pattern).expect("only pattern");
    let s_only_fn =
        associated_entities_with_bringers(&u.ast, u.ast.decls.get(only_pat).ty().expect("fn ty"));
    assert!(s_only_fn.namespaces.is_empty() && s_only_fn.classes.is_empty());
    assert!(s_only_fn.bringers_by_namespace().is_empty());

    // Function parameter packs (guaranteed per bound element) contribute `json` (`Box`).
    for fn_name in [
        "p_lref",
        "p_rref",
        "p_ptr",
        "p_val",
        "p_cvptr",
        "p_carr",
        "p_iarr",
        "p_darr",
        "p_decay_c",
        "p_decay_d",
        "p_fn_param",
        "p_fn_ret",
        "p_mptr_cls",
    ] {
        u.check_fn_param(fn_name, 0, &["json"], &[], &[("json", &["Box"])]);
    }
    u.check_fn_param(
        "p_mptr_both",
        0,
        &["json", "other"],
        &[],
        &[("json", &["Box"]), ("other", &["Other"])],
    );

    // Function-type pack (`int (*)(Box<Ts>...)`): empty pack yields `int(*)()`,
    // so it contributes nothing; `Box<T> (*)(Other<Us>...)` and
    // `Box<Ts> (*...fn)(Other<Us>...)` contribute ONLY `json` (`Box`), NOT `other`.
    u.check_fn_param("p_fnptr_only_pack", 0, &[], &[], &[]);
    for fn_name in ["p_fnptr_inner_pack", "p_nested"] {
        u.check_fn_param(fn_name, 0, &["json"], &[], &[("json", &["Box"])]);
    }
}

/// WP-4926 ([basic.lookup.argdep]/3): template-argument packs (empty pack
/// drops pack-dependent args while keeping the outer template),
/// alias/`decltype`/`__typeof_unqual__` packs, inline namespaces, concrete
/// enclosing classes, dependent member types, conflicting member
/// specializations, and bare parameter-pack negative controls.
#[test]
fn associated_entities_pack_expansion_targs_aliases_members_and_controls() {
    let u = parse(
        "namespace legacy {\n\
           namespace json {\n\
             template<class T> struct Box {\n\
               struct Inner {};\n\
               enum class Kind { A };\n\
               template<class U> struct Nested {};\n\
             };\n\
             template<class... Xs> struct VBox {};\n\
           }\n\
           inline namespace v1 { template<class T> struct InlBox {}; }\n\
         }\n\
         namespace other {\n\
           template<class T> struct Other {};\n\
           template<class... Xs> struct Outer {};\n\
           template<template<class> class... TTs> struct WTPack {};\n\
         }\n\
         namespace host_ns { struct Host { template<class T> struct HBox {}; }; }\n\
         namespace concrete_ns { struct Tag {}; }\n\
         namespace alias_ns {\n\
           template<class T> using Alias = legacy::json::Box<T>;\n\
           template<class T> using ConstRefAlias = const legacy::json::Box<T>&;\n\
           template<class T> using IdAlias = T;\n\
         }\n\
         namespace spec_ns {\n\
           template<class T> struct Special {\n\
             struct Inner {};\n\
             template<class U> struct Nested {};\n\
           };\n\
           template<> struct Special<int> {\n\
             using Inner = int;\n\
             template<class U> static constexpr int Nested = 0;\n\
           };\n\
         }\n\
         template<class... Ts, class... Us> void p_targ_packs(\n\
           const other::Outer<legacy::json::Box<Ts>...>&, const other::Outer<Ts...>&,\n\
           const other::Outer<const legacy::json::Box<Ts>&...>&,\n\
           const other::Outer<legacy::json::Box<Ts>..., other::Other<Us>...>&,\n\
           const other::WTPack<spec_ns::Special<Ts>::template Nested...>&,\n\
           const legacy::json::VBox<Ts...>&\n\
         );\n\
         template<class... Ts> void p_alias_decl(\n\
           alias_ns::Alias<Ts>..., alias_ns::ConstRefAlias<Ts>..., alias_ns::IdAlias<Ts>...,\n\
           decltype(concrete_ns::Tag{}) (*...fn)(Ts), decltype(Ts{})...,\n\
           __typeof_unqual__(const legacy::json::Box<Ts>)...\n\
         );\n\
         template<class... Ts> void p_inl_mem_dep(\n\
           const legacy::v1::InlBox<Ts>&..., const host_ns::Host::HBox<Ts>&...,\n\
           const typename legacy::json::Box<Ts>::Inner&..., typename legacy::json::Box<Ts>::Kind...,\n\
           const typename legacy::json::Box<Ts>::template Nested<other::Other<Ts>>&...,\n\
           typename spec_ns::Special<Ts>::Inner...\n\
         );\n\
         template<class... Ts, template<class> class TT, template<class> class... TTs>\n\
         void p_neg_bare(\n\
           Ts..., const Ts&..., Ts&&..., Ts*..., void (*...fn)(Ts),\n\
           typename Ts::Inner..., TT<Ts>..., TTs<Ts>...\n\
         );\n",
    );

    // Template-argument packs (`Outer<Box<Ts>...>`, etc.): empty pack drops
    // pack-dependent entities, so ONLY the outer class template is guaranteed.
    for idx in 0..=3 {
        u.check_fn_param("p_targ_packs", idx, &["other"], &[], &[("other", &["Outer"])]);
    }
    u.check_fn_param("p_targ_packs", 4, &["other"], &[], &[("other", &["WTPack"])]);
    // `VBox<Ts...>` still guarantees `VBox` / `json` even when `Ts` is empty.
    u.check_fn_param("p_targ_packs", 5, &["json"], &[], &[("json", &["VBox"])]);

    for idx in [0, 1, 5] {
        u.check_fn_param("p_alias_decl", idx, &["json"], &[], &[("json", &["Box"])]);
    }
    for idx in [2, 4] {
        u.check_fn_param("p_alias_decl", idx, &[], &[], &[]);
    }
    u.check_fn_param("p_alias_decl", 3, &["concrete_ns"], &["Tag"], &[("concrete_ns", &["Tag"])]);

    let inl = &[("legacy", &["InlBox"][..]), ("v1", &["InlBox"][..])];
    u.check_fn_param("p_inl_mem_dep", 0, &["legacy", "v1"], &[], inl);
    let hb = &[("host_ns", &["HBox", "Host"][..])];
    u.check_fn_param("p_inl_mem_dep", 1, &["host_ns"], &["Host"], hb);
    u.check_fn_param("p_inl_mem_dep", 2, &["json"], &[], &[("json", &["Box", "Inner"])]);
    u.check_fn_param("p_inl_mem_dep", 3, &["json"], &[], &[("json", &["Box", "Kind"])]);
    let no = &[("json", &["Nested"][..]), ("other", &["Other"][..])];
    u.check_fn_param("p_inl_mem_dep", 4, &["json", "other"], &[], no);
    u.check_fn_param("p_inl_mem_dep", 5, &[], &[], &[]);

    for idx in 0..8 {
        u.check_fn_param("p_neg_bare", idx, &[], &[], &[]);
    }
}

/// WP-4926: C++26 pack indexing (`PackIndexing`) computes the intersection of
/// guaranteed associated entities across every element of a substituted pack.
#[test]
fn associated_entities_pack_indexing_intersection() {
    let u = parse(
        "namespace a {\n\
           struct A {};\n\
           struct A2 {};\n\
           struct DerivedA : A {};\n\
         }\n\
         namespace b { struct B {}; }\n\
         namespace box_ns { template<class T> struct Box {}; }\n\
         template<class... Ts> void f_pi(Ts...[0], const box_ns::Box<Ts...[0]>&);\n\
         template<class... Ts> struct S {\n\
           using First = Ts...[0];\n\
           First first_val;\n\
           template<int I> void h_idx_pack(Ts...[I]);\n\
           template<int I> void hb_idx_pack(const box_ns::Box<Ts...[I]>&);\n\
           template<int... Is> void h_idx_param_pack(Ts...[Is]...);\n\
         };\n\
         template<class... Ts> struct SEmpty {\n\
           template<int I> void h_empty_idx(Ts...[I]);\n\
         };\n\
         S<a::A, b::B> s_ab;\n\
         S<a::A, a::A2> s_same_ns;\n\
         S<a::A, a::A> s_same_cls;\n\
         S<a::A, a::DerivedA> s_derived;\n\
         SEmpty<> s_empty;\n",
    );

    u.check_fn_param("f_pi", 0, &[], &[], &[]);
    u.check_fn_param("f_pi", 1, &["box_ns"], &[], &[("box_ns", &["Box"])]);

    let check_ty = |ty: QualType, ns: &[&str], cls: &[&str], br: &[(&str, &[&str])], tag: &str| {
        let s = associated_entities_with_bringers(&u.ast, ty);
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "{tag} assoc");
        let exp: Vec<_> = br.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(u.assoc_bringers(&s), exp, "{tag} bringers");
    };

    // Resolved pack index (`S<a::A, b::B>::First` = `a::A`): ONLY `a` (`A`), NOT `b` (`B`).
    let s_ab_def = u.ast.definition(u.ast.types.as_record(u.var_type("s_ab")).unwrap()).unwrap();
    let first_field = u
        .ast
        .decls
        .ids()
        .find(|&d| {
            u.ast.decls.get(d).ctx() == Some(s_ab_def)
                && u.ast.decls.get(d).kind() == DeclKind::Field
                && u.name(d) == "first_val"
        })
        .expect("first_val");
    check_ty(u.ast.decls.get(first_field).ty().unwrap(), &["a"], &["A"], &[("a", &["A"])], "first");

    // Disjoint elements (`S<a::A, b::B>`): empty intersection (`Box<Ts...[I]>` -> only `box_ns`).
    check_ty(u.spec_member_param("s_ab", "h_idx_pack", 0), &[], &[], &[], "idx_disjoint");
    check_ty(
        u.spec_member_param("s_ab", "hb_idx_pack", 0),
        &["box_ns"],
        &[],
        &[("box_ns", &["Box"])],
        "idx_disjoint_box",
    );
    check_ty(u.spec_member_param("s_ab", "h_idx_param_pack", 0), &[], &[], &[], "idx_pp_disjoint");

    // Same namespace, different classes (`S<a::A, a::A2>`): shared namespace `a` (fallback bringer).
    let a_ns = &[("a", &["a"][..])];
    check_ty(u.spec_member_param("s_same_ns", "h_idx_pack", 0), &["a"], &[], a_ns, "idx_same_ns");
    check_ty(
        u.spec_member_param("s_same_ns", "hb_idx_pack", 0),
        &["a", "box_ns"],
        &[],
        &[("a", &["a"]), ("box_ns", &["Box"])],
        "idx_same_ns_box",
    );
    check_ty(
        u.spec_member_param("s_same_ns", "h_idx_param_pack", 0),
        &["a"],
        &[],
        a_ns,
        "idx_pp_same_ns",
    );

    // Same class (`S<a::A, a::A>`) and shared base (`S<a::A, a::DerivedA>`): class `A` + ns `a`.
    let a_cls = &[("a", &["A"][..])];
    check_ty(u.spec_member_param("s_same_cls", "h_idx_pack", 0), &["a"], &["A"], a_cls, "same_cls");
    check_ty(u.spec_member_param("s_derived", "h_idx_pack", 0), &["a"], &["A"], a_cls, "derived");

    // Empty pack (`SEmpty<>`): empty.
    check_ty(u.spec_member_param("s_empty", "h_empty_idx", 0), &[], &[], &[], "idx_empty");
}

/// WP-4926: partially-substituted packs (`SubstTemplateTypeParmPack`,
/// `SubstTemplateTemplateParmPack`) inside top-level parameter packs and
/// template argument lists.
#[test]
fn associated_entities_pack_indexing_and_partial_subst_packs() {
    let u = parse(
        "namespace a { struct A {}; template<class T> struct BoxA {}; }\n\
         namespace b { struct B {}; template<class T> struct BoxB {}; }\n\
         namespace alias_ns { template<class T> using IdAlias = T; }\n\
         namespace other { template<template<class> class... TTs> struct WTPack {}; }\n\
         template<class... Ts> struct S {\n\
           template<class... Us> void g_type_pack(void (*...fn)(Ts, Us));\n\
         };\n\
         template<class... Ts> struct SEmpty {\n\
           template<class... Us> void g_empty_pack(void (*...fn)(Ts, Us));\n\
         };\n\
         template<template<class> class... TTs> struct ST {\n\
           template<class... Us> void g_tt_spec(TTs<Us>...);\n\
           template<template<class> class... UTTs> void g_tt_arg(\n\
             const other::WTPack<TTs...>&, const other::WTPack<TTs..., UTTs...>&\n\
           );\n\
         };\n\
         template<template<class> class... TTs> struct STAlias {\n\
           template<class... Us> void g_tt_alias(TTs<Us>...);\n\
           template<template<class> class... UTTs> void g_tt_alias_arg(\n\
             const other::WTPack<TTs..., UTTs...>&\n\
           );\n\
         };\n\
         S<a::A, b::B> s_ab; SEmpty<> s_empty;\n\
         ST<a::BoxA, b::BoxB> st_ab; STAlias<alias_ns::IdAlias> st_alias;\n",
    );

    let check_ty = |ty: QualType, ns: &[&str], cls: &[&str], br: &[(&str, &[&str])], tag: &str| {
        let s = associated_entities_with_bringers(&u.ast, ty);
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "{tag} assoc");
        let exp: Vec<_> = br.iter().map(|(k, v)| ((*k).to_owned(), strs(v))).collect();
        assert_eq!(u.assoc_bringers(&s), exp, "{tag} bringers");
    };

    check_ty(
        u.spec_member_param("s_ab", "g_type_pack", 0),
        &["a", "b"],
        &["A", "B"],
        &[("a", &["A"]), ("b", &["B"])],
        "g_type_pack",
    );
    check_ty(u.spec_member_param("s_empty", "g_empty_pack", 0), &[], &[], &[], "empty_pack");

    // Partially-substituted template template packs (class templates vs alias templates).
    let ab_br = &[("a", &["BoxA"][..]), ("b", &["BoxB"][..])];
    let ab_wt = &[("a", &["BoxA"][..]), ("b", &["BoxB"][..]), ("other", &["WTPack"][..])];
    check_ty(u.spec_member_param("st_ab", "g_tt_spec", 0), &["a", "b"], &[], ab_br, "tt_spec");
    check_ty(
        u.spec_member_param("st_ab", "g_tt_arg", 0),
        &["a", "b", "other"],
        &["WTPack"],
        ab_wt,
        "tt_conc",
    );
    check_ty(
        u.spec_member_param("st_ab", "g_tt_arg", 1),
        &["a", "b", "other"],
        &[],
        ab_wt,
        "tt_dep",
    );
    check_ty(u.spec_member_param("st_alias", "g_tt_alias", 0), &[], &[], &[], "tt_alias_spec");
    check_ty(
        u.spec_member_param("st_alias", "g_tt_alias_arg", 0),
        &["alias_ns", "other"],
        &[],
        &[("alias_ns", &["IdAlias"]), ("other", &["WTPack"])],
        "tt_alias_arg",
    );
}

/// WP-4926: `add_type_associated_concrete` keeps strict concrete-only behavior
/// on pack expansions (matching Clang 19/22 Sema ADL), and pack-expansion
/// `AssocSet` queries survive a PCH snapshot round-trip identically.
#[test]
fn associated_entities_pack_expansion_concrete_mode_and_pch_roundtrip() {
    let u = parse(
        "namespace legacy {\n\
           namespace json {\n\
             template<class T> struct Box { T v; struct Inner {}; };\n\
             template<class... Ts> int only(const Box<Ts> &...bs) { return int(sizeof...(bs)); }\n\
           }\n\
         }\n\
         namespace concrete_ns { struct Tag {}; }\n\
         namespace other { template<class... Xs> struct Outer {}; }\n\
         template<int... Ns> void f_nontype(concrete_ns::Tag (&...arrs)[Ns]);\n\
         template<class... Ts> void f_fn_concrete(void (*...fns)(concrete_ns::Tag, Ts));\n\
         template<class... Ts> void f_mixed(const concrete_ns::Tag&, const legacy::json::Box<Ts>&...);\n\
         template<class... Ts> void f_pch_shapes(\n\
           const legacy::json::Box<Ts>&..., const other::Outer<legacy::json::Box<Ts>...>&,\n\
           const typename legacy::json::Box<Ts>::Inner&..., int (*)(legacy::json::Box<Ts>...)\n\
         );\n",
    );

    for fn_name in ["f_nontype", "f_fn_concrete"] {
        u.check_fn_param(fn_name, 0, &["concrete_ns"], &["Tag"], &[("concrete_ns", &["Tag"])]);
        let mut s_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&u.ast, u.fn_param_type(fn_name, 0), &mut s_conc, 0, &|| {
            std_meta(&u.ast)
        });
        assert!(s_conc.namespaces.is_empty() && s_conc.classes.is_empty(), "{fn_name} concrete");
    }

    // Function type `void(const Tag&, const Box<Ts>&...)`: only `Tag` is
    // guaranteed across every specialization (`Ts = {}` yields `void(const Tag&)`).
    // Querying parameter 1 (`const Box<Ts>&...`) directly yields `json` (`Box`)
    // in dependent mode and nothing in concrete mode.
    let mixed_ft = u.one(DeclKind::FunctionTemplate, "f_mixed");
    let mixed_pat = u.ast.template_info(mixed_ft).and_then(|i| i.pattern).expect("pattern");
    let mixed_ty = u.ast.decls.get(mixed_pat).ty().expect("fn ty");
    let s_mixed_dep = associated_entities_with_bringers(&u.ast, mixed_ty);
    assert_eq!(u.format_assoc(&s_mixed_dep), (strs(&["concrete_ns"]), strs(&["Tag"]), vec![]));
    let mut s_mixed_conc = AssocSet::with_bringers();
    add_type_associated_concrete(&u.ast, mixed_ty, &mut s_mixed_conc, 0, &|| std_meta(&u.ast));
    assert_eq!(u.format_assoc(&s_mixed_conc), (strs(&["concrete_ns"]), strs(&["Tag"]), vec![]));
    u.check_fn_param("f_mixed", 1, &["json"], &[], &[("json", &["Box"])]);
    let mut s_p1_conc = AssocSet::with_bringers();
    add_type_associated_concrete(&u.ast, u.fn_param_type("f_mixed", 1), &mut s_p1_conc, 0, &|| {
        std_meta(&u.ast)
    });
    assert!(s_p1_conc.namespaces.is_empty() && s_p1_conc.classes.is_empty());

    // Sema ADL guard: pack-expansion overload-set arg must stay ill-formed (matching Clang 19/22).
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let adl_src = "namespace legacy { struct Tag {}; void bar(void (*)(Tag (&)[1])) {} }\n\
                   template<int... Ns> void foo(legacy::Tag (&...)[Ns]);\n\
                   void test() { bar(foo); }\n";
    let file = sm.add_virtual("adl_pack.cpp", adl_src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions { std: Std::Cxx26, ..ParseOptions::default() };
    let _ = parse_file(&sm, &i, file, &engine, Target::for_arch(Arch::X86_64), &opts);
    assert!(sink.take().iter().any(|d| d.level >= Level::Error), "bar(foo) must stay ill-formed");

    // PCH snapshot round-trip.
    let bytes = kiln_snap::to_bytes(&u.ast);
    let restored: Ast = kiln_snap::from_bytes(&bytes).expect("AST snapshot decodes");
    let u_restored = Unit { ast: restored, i: Arc::clone(&u.i) };
    for (fn_name, idx) in [
        ("only", 0),
        ("f_nontype", 0),
        ("f_fn_concrete", 0),
        ("f_pch_shapes", 0),
        ("f_pch_shapes", 1),
        ("f_pch_shapes", 2),
        ("f_pch_shapes", 3),
    ] {
        let orig = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        let post = associated_entities_with_bringers(
            &u_restored.ast,
            u_restored.fn_param_type(fn_name, idx),
        );
        assert_eq!(orig.namespaces, post.namespaces, "PCH ns {fn_name}[{idx}]");
        assert_eq!(orig.classes, post.classes, "PCH classes {fn_name}[{idx}]");
        assert_eq!(orig.enums, post.enums, "PCH enums {fn_name}[{idx}]");
        assert_eq!(
            orig.bringers_by_namespace(),
            post.bringers_by_namespace(),
            "PCH bringers {fn_name}[{idx}]"
        );
    }
}

/// WP-4926: pack-expansion `AssocSet` queries survive a C++20 module BMI
/// native declaration image round-trip identically.
#[test]
fn associated_entities_pack_expansion_bmi_roundtrip() {
    let parse_mod = |m_src: &str, record: bool, files: Vec<(String, std::path::PathBuf)>| {
        let sm = SourceManager::new();
        let file = sm.add_virtual("m.cppm", m_src.to_owned()).expect("location space");
        let interner = Arc::new(Interner::new());
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let opts = ParseOptions {
            std: Std::Cxx20,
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
        let (tu, mut pp) = kiln_parse::parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &engine,
            Target::for_arch(Arch::X86_64),
            &opts,
            kiln_parse::ConstexprLimits::default(),
        );
        assert_eq!(engine.error_count(), 0, "unexpected errors in module:\n{m_src}");
        let imports: Vec<Option<String>> =
            pp.image_imports().iter().map(|i| i.replayed.clone()).collect();
        let cap = pp.take_capsule();
        drop(pp);
        (Unit { ast: tu.ast, i: Arc::clone(&interner) }, tu.image, cap, imports)
    };

    let dir = std::env::temp_dir().join(format!("kiln-wp4926-bmi-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let bmi = dir.join("pack_assoc.kbm");

    let iface = "export module pack_assoc;\n\
                 export namespace legacy {\n\
                   namespace json {\n\
                     template<class T> struct Box { T v; };\n\
                     template<class... Ts> int only(const Box<Ts> &...bs) {\n\
                       return int(sizeof...(bs));\n\
                     }\n\
                   }\n\
                 }\n\
                 export namespace other { template<class... Xs> struct Outer {}; }\n\
                 export template<class... Ts> void f_bmi(\n\
                   const legacy::json::Box<Ts>&...,\n\
                   const other::Outer<legacy::json::Box<Ts>...>&\n\
                 );\n";
    let (u_mod, image, cap, _) = parse_mod(iface, true, Vec::new());
    let image = image.expect("declaration image");
    assert_eq!(image.fallback, None, "pack-expansion templates must carry in BMI image");
    let mut cap = cap.expect("capsule");
    cap.sections
        .push(kiln_pp::bmi::Section { tag: kiln_pp::bmi::SECTION_IMAGE, bytes: image.bytes });
    std::fs::write(&bmi, kiln_pp::bmi::write(&cap)).expect("write bmi");

    let consumer = "import pack_assoc;\nint call_it() { return legacy::json::only(legacy::json::Box<int>{1}); }\n";
    let (u_imp, _, _, imports) = parse_mod(consumer, false, vec![("pack_assoc".to_owned(), bmi)]);
    assert_eq!(imports, vec![None], "module import must use native BMI image without replay");

    u_imp.check_fn_param("only", 0, &["json"], &[], &[("json", &["Box"])]);
    u_imp.check_fn_param("f_bmi", 0, &["json"], &[], &[("json", &["Box"])]);
    u_imp.check_fn_param("f_bmi", 1, &["other"], &[], &[("other", &["Outer"])]);
    for (fn_name, idx) in [("only", 0), ("f_bmi", 0), ("f_bmi", 1)] {
        let orig = associated_entities_with_bringers(&u_mod.ast, u_mod.fn_param_type(fn_name, idx));
        let imp = associated_entities_with_bringers(&u_imp.ast, u_imp.fn_param_type(fn_name, idx));
        assert_eq!(
            u_mod.format_assoc(&orig),
            u_imp.format_assoc(&imp),
            "BMI assoc {fn_name}[{idx}]"
        );
        assert_eq!(
            u_mod.assoc_bringers(&orig),
            u_imp.assoc_bringers(&imp),
            "BMI bringers {fn_name}[{idx}]"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

/// WP-5009 (`spec/ast.md` §29.2): recursion exceeding `MAX_ASSOC_DEPTH` marks
/// `AssocIncompleteReason::DepthLimit` in both dependent and concrete modes
/// (nested template arguments and deep dependent member-class qualifiers),
/// while shallow equivalents remain complete.
#[test]
fn associated_entities_incomplete_depth_truncation() {
    let mut deep_dep_ty = String::from("deep::Leaf<T>");
    let mut deep_conc_ty = String::from("deep::Leaf<int>");
    for _ in 0..40 {
        deep_dep_ty = format!("box::Box<{deep_dep_ty}>");
        deep_conc_ty = format!("box::Box<{deep_conc_ty}>");
    }

    // Deep dependent member-class qualifier chain (`M0<T>::M1::...::M66::Leaf`).
    let mut nested_defs = String::from("template<class T> struct M0 {\n");
    for i in 1..=66 {
        let _ = writeln!(nested_defs, "struct M{i} {{");
    }
    nested_defs.push_str("struct Leaf {};\n");
    for _ in 0..=66 {
        nested_defs.push_str("};\n");
    }
    let mut deep_nns = String::from("typename chain_ns::M0<T>");
    for i in 1..=66 {
        let _ = write!(deep_nns, "::M{i}");
    }
    deep_nns.push_str("::Leaf");

    let src = format!(
        "namespace box {{ template<class T> struct Box {{ T v; }}; }}\n\
         namespace deep {{ template<class T> struct Leaf {{}}; }}\n\
         namespace chain_ns {{\n\
         {nested_defs}\n\
         }}\n\
         template<class T> int deep_hook({deep_dep_ty});\n\
         template<class T> int shallow_hook(box::Box<deep::Leaf<T>>);\n\
         template<class T> int deep_nns_hook({deep_nns});\n\
         template<class T> int shallow_nns_hook(typename chain_ns::M0<T>::M1::M2);\n\
         {deep_conc_ty} deep_concrete;\n\
         box::Box<deep::Leaf<int>> shallow_concrete;\n"
    );
    let u = parse(&src);

    // Dependent 40-deep nesting exceeds `MAX_ASSOC_DEPTH`: drops `deep` and marks `DepthLimit`.
    let s_deep_dep = associated_entities_with_bringers(&u.ast, u.fn_param_type("deep_hook", 0));
    assert_eq!(u.format_assoc(&s_deep_dep), (strs(&["box"]), vec![], vec![]));
    assert!(s_deep_dep.is_incomplete());
    assert!(!s_deep_dep.is_complete());
    assert_eq!(s_deep_dep.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);

    // Shallow dependent positive control has NO incomplete mark.
    let s_shallow_dep =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("shallow_hook", 0));
    assert_eq!(u.format_assoc(&s_shallow_dep), (strs(&["box", "deep"]), vec![], vec![]));
    assert!(s_shallow_dep.is_complete());
    assert_eq!(s_shallow_dep.incomplete_reasons(), AssocIncompleteReasons::NONE);

    // Concrete 40-deep nesting marks `DepthLimit` in both dependent and concrete-only entry points.
    let deep_conc_qt = u.var_type("deep_concrete");
    let s_deep_conc = associated_entities_with_bringers(&u.ast, deep_conc_qt);
    assert_eq!(u.format_assoc(&s_deep_conc).0, strs(&["box"]));
    assert!(s_deep_conc.is_incomplete());
    assert_eq!(s_deep_conc.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);

    let mut s_deep_conc_only = AssocSet::with_bringers();
    add_type_associated_concrete(&u.ast, deep_conc_qt, &mut s_deep_conc_only, 0, &|| {
        std_meta(&u.ast)
    });
    assert_eq!(u.format_assoc(&s_deep_conc_only).0, strs(&["box"]));
    assert!(s_deep_conc_only.is_incomplete());
    assert_eq!(s_deep_conc_only.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);

    // Shallow concrete positive control has NO incomplete mark.
    let s_shallow_conc = associated_entities_with_bringers(&u.ast, u.var_type("shallow_concrete"));
    assert_eq!(u.format_assoc(&s_shallow_conc).0, strs(&["box", "deep"]));
    assert!(s_shallow_conc.is_complete());
    assert_eq!(s_shallow_conc.incomplete_reasons(), AssocIncompleteReasons::NONE);

    // Deep dependent NNS chain hits `MAX_ASSOC_DEPTH` and marks `DepthLimit`.
    let s_deep_nns = associated_entities_with_bringers(&u.ast, u.fn_param_type("deep_nns_hook", 0));
    assert_eq!(u.format_assoc(&s_deep_nns), (vec![], vec![], vec![]));
    assert!(s_deep_nns.is_incomplete());
    assert_eq!(s_deep_nns.incomplete_reasons(), AssocIncompleteReasons::DEPTH_LIMIT);

    // Shallow dependent NNS positive control has NO incomplete mark.
    let s_shallow_nns =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("shallow_nns_hook", 0));
    assert_eq!(u.format_assoc(&s_shallow_nns), (strs(&["chain_ns"]), vec![], vec![]));
    assert!(s_shallow_nns.is_complete());
    assert_eq!(s_shallow_nns.incomplete_reasons(), AssocIncompleteReasons::NONE);
}

/// WP-5009 (`spec/ast.md` §29.2): encountering `std::meta::info` (`^^int` /
/// `decltype(^^int)`) when `std::meta` is absent marks
/// `AssocIncompleteReason::MissingStdMeta` in both dependent and concrete
/// modes; declaring `namespace std { namespace meta {} }` (with or without
/// `operators`) clears it.
#[test]
fn associated_entities_incomplete_missing_std_meta() {
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };

    // Absent `std::meta`: concrete and dependent uses mark `MissingStdMeta`.
    let u_absent = parse_with(
        "namespace box { template<class T> struct Box {}; }\n\
         constexpr auto r = ^^int;\n\
         const decltype(^^int) *pr = nullptr;\n\
         template<class T> void dep_meta(void (*)(box::Box<T>, decltype(^^int)));\n",
        "t_absent.cpp",
        &opts,
    );
    for v in ["r", "pr"] {
        let s = associated_entities_with_bringers(&u_absent.ast, u_absent.var_type(v));
        assert_eq!(u_absent.format_assoc(&s), (vec![], vec![], vec![]), "{v}");
        assert!(s.is_incomplete(), "{v}");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::MISSING_STD_META, "{v}");
    }
    let mut s_conc = AssocSet::with_bringers();
    add_type_associated_concrete(&u_absent.ast, u_absent.var_type("r"), &mut s_conc, 0, &|| {
        std_meta(&u_absent.ast)
    });
    assert!(s_conc.is_incomplete());
    assert_eq!(s_conc.incomplete_reasons(), AssocIncompleteReasons::MISSING_STD_META);

    let s_dep =
        associated_entities_with_bringers(&u_absent.ast, u_absent.fn_param_type("dep_meta", 0));
    assert_eq!(u_absent.format_assoc(&s_dep), (strs(&["box"]), vec![], vec![]));
    assert!(s_dep.is_incomplete());
    assert_eq!(s_dep.incomplete_reasons(), AssocIncompleteReasons::MISSING_STD_META);

    // Present `namespace std { namespace meta {} }` (even without `operators`): complete.
    let u_present = parse_with(
        "namespace std { namespace meta {} }\n\
         namespace box { template<class T> struct Box {}; }\n\
         constexpr auto r = ^^int;\n\
         const decltype(^^int) *pr = nullptr;\n\
         template<class T> void dep_meta(void (*)(box::Box<T>, decltype(^^int)));\n",
        "t_present.cpp",
        &opts,
    );
    for v in ["r", "pr"] {
        let s = associated_entities_with_bringers(&u_present.ast, u_present.var_type(v));
        assert_eq!(u_present.format_assoc(&s), (strs(&["meta"]), vec![], vec![]), "{v}");
        assert!(s.is_complete(), "{v}");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "{v}");
    }
    let s_dep_ok =
        associated_entities_with_bringers(&u_present.ast, u_present.fn_param_type("dep_meta", 0));
    assert_eq!(u_present.format_assoc(&s_dep_ok), (strs(&["box", "meta"]), vec![], vec![]));
    assert!(s_dep_ok.is_complete());
    assert_eq!(s_dep_ok.incomplete_reasons(), AssocIncompleteReasons::NONE);
}

/// WP-5009 (`spec/ast.md` §29.2): uninstantiated class template specializations
/// and uninstantiated member classes of instantiated specializations mark
/// `UninstantiatedSpecialization`, while their instantiated counterparts remain
/// complete.
#[test]
fn associated_entities_incomplete_uninstantiated_specializations() {
    let u = parse(
        "namespace b { template<class T> struct Base {}; }\n\
         namespace d {\n\
           template<class T> struct D : b::Base<T> {};\n\
           template<class T> struct Outer {\n\
             struct Inner : b::Base<T> {};\n\
           };\n\
         }\n\
         d::D<int> *uninst_spec;\n\
         d::D<long> inst_spec;\n\
         d::Outer<int> inst_outer;\n\
         d::Outer<int>::Inner *uninst_member_cls;\n\
         d::Outer<long>::Inner inst_member_cls;\n",
    );

    // Uninstantiated class template specialization (`d::D<int>*`): concrete + dependent modes.
    let s_uninst = associated_entities_with_bringers(&u.ast, u.var_type("uninst_spec"));
    assert_eq!(u.format_assoc(&s_uninst), (strs(&["d"]), strs(&["D"]), vec![]));
    assert!(s_uninst.is_incomplete());
    assert_eq!(
        s_uninst.incomplete_reasons(),
        AssocIncompleteReasons::UNINSTANTIATED_SPECIALIZATION
    );

    let mut s_uninst_conc = AssocSet::default();
    add_type_associated_concrete(&u.ast, u.var_type("uninst_spec"), &mut s_uninst_conc, 0, &|| {
        std_meta(&u.ast)
    });
    assert!(s_uninst_conc.is_incomplete());
    assert_eq!(
        s_uninst_conc.incomplete_reasons(),
        AssocIncompleteReasons::UNINSTANTIATED_SPECIALIZATION
    );

    // Instantiated specialization positive control: complete.
    let s_inst = associated_entities_with_bringers(&u.ast, u.var_type("inst_spec"));
    assert_eq!(u.format_assoc(&s_inst), (strs(&["b", "d"]), strs(&["Base", "D"]), vec![]));
    assert!(s_inst.is_complete());

    // Uninstantiated member class of instantiated specialization (`Outer<int>::Inner*`).
    let s_uninst_mem = associated_entities_with_bringers(&u.ast, u.var_type("uninst_member_cls"));
    assert_eq!(u.format_assoc(&s_uninst_mem), (strs(&["d"]), strs(&["Inner", "Outer"]), vec![]));
    assert!(s_uninst_mem.is_incomplete());
    assert_eq!(
        s_uninst_mem.incomplete_reasons(),
        AssocIncompleteReasons::UNINSTANTIATED_SPECIALIZATION
    );

    // Instantiated member class positive control: complete.
    let s_inst_mem = associated_entities_with_bringers(&u.ast, u.var_type("inst_member_cls"));
    assert_eq!(
        u.format_assoc(&s_inst_mem),
        (strs(&["b", "d"]), strs(&["Base", "Inner", "Outer"]), vec![])
    );
    assert!(s_inst_mem.is_complete());
}

/// WP-5009 (`spec/ast.md` §29.2): plain never-defined non-template classes
/// (`p::Impl*`, `p::UP<p::Impl>`) and forward-declared explicit specializations
/// (`fx::S<int>*`) have no bases anywhere in the finished unit and are exact
/// (`is_complete() == true`), whereas undefined template patterns and undefined
/// specializations reached during dependent-member lookup or conflict checking
/// mark `IncompleteClass`.
#[test]
fn associated_entities_incomplete_classes_and_dependent_members() {
    let u = parse(
        "namespace p {\n\
           struct Impl;\n\
           template<class T> struct UP { T *ptr; };\n\
         }\n\
         namespace fx {\n\
           template<class T> struct S {};\n\
           template<> struct S<int>;\n\
         }\n\
         namespace fwd_ns {\n\
           enum class OpaqueE : int;\n\
           template<class T> struct FwdTmpl;\n\
         }\n\
         namespace dep_mem {\n\
           template<class T> struct OuterFwd {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct OuterFwd<int>::Mid;\n\
           template<class T> struct OuterRedef {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
           template<> struct OuterRedef<int>::Mid { using Deep = int; };\n\
           template<class T> struct OuterOk {\n\
             struct Mid { struct Deep {}; };\n\
           };\n\
         }\n\
         p::UP<p::Impl> up_impl;\n\
         p::Impl *impl_ptr;\n\
         fx::S<int> *fwd_expl_spec;\n\
         fwd_ns::OpaqueE opaque_enum;\n\
         template<class T> void f_dep_checks(\n\
           typename fwd_ns::FwdTmpl<T>::Inner,\n\
           typename dep_mem::OuterFwd<T>::Mid::Deep,\n\
           typename dep_mem::OuterRedef<T>::Mid::Deep,\n\
           typename dep_mem::OuterOk<T>::Mid::Deep\n\
         );\n",
    );

    // Plain incomplete non-template class (`p::Impl*`, `p::UP<p::Impl>`) and
    // forward-declared explicit specialization (`fx::S<int>*`) are exact in
    // both dependent and concrete modes.
    for (v, exp_ns, exp_cls) in [
        ("up_impl", &["p"][..], &["Impl", "UP"][..]),
        ("impl_ptr", &["p"][..], &["Impl"][..]),
        ("fwd_expl_spec", &["fx"][..], &["S"][..]),
    ] {
        let qt = u.var_type(v);
        let s = associated_entities_with_bringers(&u.ast, qt);
        assert_eq!(u.format_assoc(&s), (strs(exp_ns), strs(exp_cls), vec![]), "{v}");
        assert!(s.is_complete(), "{v} dep");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "{v} dep");

        let mut s_conc = AssocSet::with_bringers();
        add_type_associated_concrete(&u.ast, qt, &mut s_conc, 0, &|| std_meta(&u.ast));
        assert_eq!(u.format_assoc(&s_conc), (strs(exp_ns), strs(exp_cls), vec![]), "{v} conc");
        assert!(s_conc.is_complete(), "{v} conc");
        assert_eq!(s_conc.incomplete_reasons(), AssocIncompleteReasons::NONE, "{v} conc");
    }

    // Opaque forward-declared enum has no bases: complete.
    let s_enum = associated_entities_with_bringers(&u.ast, u.var_type("opaque_enum"));
    assert_eq!(u.format_assoc(&s_enum), (strs(&["fwd_ns"]), vec![], strs(&["OpaqueE"])));
    assert!(s_enum.is_complete());

    // Dependent member on forward-declared template (`FwdTmpl<T>::Inner`): `IncompleteClass`.
    let s_fwd_tmpl = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep_checks", 0));
    assert_eq!(u.format_assoc(&s_fwd_tmpl), (vec![], vec![], vec![]));
    assert!(s_fwd_tmpl.is_incomplete());
    assert_eq!(s_fwd_tmpl.incomplete_reasons(), AssocIncompleteReasons::INCOMPLETE_CLASS);

    // Dependent member suppressed by forward-declared explicit member spec:
    // both `IncompleteClass` and `SpecializedTemplate`.
    let s_outer_fwd = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep_checks", 1));
    assert_eq!(u.format_assoc(&s_outer_fwd), (vec![], vec![], vec![]));
    assert!(s_outer_fwd.is_incomplete());
    assert_eq!(
        s_outer_fwd.incomplete_reasons(),
        AssocIncompleteReasons::INCOMPLETE_CLASS | AssocIncompleteReasons::SPECIALIZED_TEMPLATE
    );

    // Dependent member suppressed by *defined* conflicting member spec: fails closed.
    let s_outer_redef =
        associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep_checks", 2));
    assert_eq!(u.format_assoc(&s_outer_redef), (vec![], vec![], vec![]));
    assert!(s_outer_redef.is_incomplete());
    assert_eq!(
        s_outer_redef.incomplete_reasons(),
        AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER
            | AssocIncompleteReasons::SPECIALIZED_TEMPLATE
    );

    // Dependent member with no conflicts: guaranteed `{dep_mem}`, complete.
    let s_outer_ok = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_dep_checks", 3));
    assert_eq!(u.format_assoc(&s_outer_ok), (strs(&["dep_mem"]), vec![], vec![]));
    assert!(s_outer_ok.is_complete());
}

/// WP-5009 (`spec/ast.md` §29.2): strict fail-closed dependent member lookup
/// marks `UnresolvedDependentMember` for inherited members, aliases/typedefs/
/// using-declarations, injected-class-names, shared-namespace and disjoint
/// specialization conflicts, redeclaring specializations, and absent members,
/// while marking base-having `const o::O<T>&` with `DependentBases` and keeping
/// base-less unspecialized `const o::Q<T>&` exact and unmarked.
#[test]
fn associated_entities_dependent_member_fail_closed_repros() {
    let u = parse(
        "namespace a { struct A {}; }\n\
         namespace n2 {\n\
           struct Base { struct I {}; template<class U> struct M {}; };\n\
           struct Base2 { struct I {}; };\n\
         }\n\
         namespace n3 { struct X {}; struct Y {}; struct Holder { struct Nested {}; }; }\n\
         namespace o {\n\
           struct Other {};\n\
           template<class T> struct O : n2::Base {};\n\
           template<class T> struct Q {};\n\
           template<class T> struct U : n2::Base { using n2::Base::I; };\n\
           template<class T> struct P {\n\
             using I = n3::X;\n\
             typedef n3::X Td;\n\
             using H = n3::Holder;\n\
             template<class V> using AliasM = n3::X;\n\
           };\n\
           template<class T> struct OC : n2::Base {};\n\
           template<> struct OC<int> : n2::Base2 {};\n\
           template<class T> struct PC { using I = n3::X; };\n\
           template<> struct PC<int> { using I = n3::Y; };\n\
           template<class T> struct QC { struct I {}; };\n\
           template<> struct QC<int> { using I = o::Other; };\n\
           template<class T> struct OConflict : n2::Base {};\n\
           template<> struct OConflict<int> { struct I {}; };\n\
           template<class T> struct PConflict { using I = n3::X; };\n\
           template<> struct PConflict<int> { using I = int; };\n\
           template<class T> struct DirectConflict { struct I {}; };\n\
           template<> struct DirectConflict<int> { using I = int; };\n\
           template<class T> struct DirectRedecl { struct I {}; };\n\
           template<> struct DirectRedecl<int> { struct I {}; };\n\
           template<class T> struct DirectPartialRedecl { struct I {}; };\n\
           template<class T> struct DirectPartialRedecl<T*> { struct I {}; };\n\
           template<class T> struct Empty {};\n\
           template<class T> struct DepBase : T {};\n\
         }\n\
         template<class T> void f_repros(\n\
           typename o::O<T>::I,\n\
           typename o::O<T>::template M<a::A>,\n\
           typename o::P<T>::I,\n\
           typename o::P<T>::Td,\n\
           typename o::U<T>::I,\n\
           typename o::P<T>::template AliasM<a::A>,\n\
           typename o::P<T>::H::Nested,\n\
           typename o::O<T>::Base,\n\
           typename o::O<T>::O,\n\
           typename o::Q<T>::Q,\n\
           const o::O<T>&,\n\
           typename o::OC<T>::I,\n\
           typename o::PC<T>::I,\n\
           typename o::QC<T>::I,\n\
           typename o::OConflict<T>::I,\n\
           typename o::PConflict<T>::I,\n\
           typename o::DirectConflict<T>::I,\n\
           typename o::DirectRedecl<T>::I,\n\
           typename o::DirectPartialRedecl<T>::I,\n\
           typename o::Empty<T>::Absent,\n\
           typename o::DepBase<T>::I,\n\
           const o::Q<T>&\n\
         );\n",
    );

    // Every non-direct or specialization-redeclared dependent member MUST be marked.
    for idx in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_repros", idx));
        assert!(s.is_incomplete(), "f_repros[{idx}] must be incomplete");
        assert!(
            s.incomplete_reasons().contains(AssocIncompleteReason::UnresolvedDependentMember),
            "f_repros[{idx}] must contain UnresolvedDependentMember, got {:?}",
            s.incomplete_reasons()
        );
    }

    // Matching-kind redeclarations (`DirectRedecl`, `DirectPartialRedecl`) keep `{o}`
    // and carry both `UnresolvedDependentMember` and `SpecializedTemplate`.
    for idx in [17, 18] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_repros", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["o"]), vec![], vec![]), "redecl[{idx}]");
        assert_eq!(
            s.incomplete_reasons(),
            AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER
                | AssocIncompleteReasons::SPECIALIZED_TEMPLATE
        );
    }

    // `const o::O<T>&` (idx 10) has base `n2::Base`: marked `DependentBases`.
    let s_o = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_repros", 10));
    assert_eq!(u.format_assoc(&s_o), (strs(&["o"]), vec![], vec![]));
    assert!(s_o.is_incomplete());
    assert_eq!(s_o.incomplete_reasons(), AssocIncompleteReasons::DEPENDENT_BASES);

    // Base-less unspecialized control `const o::Q<T>&` (idx 21): exact `{o}` and unmarked.
    let s_ctrl = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_repros", 21));
    assert_eq!(u.format_assoc(&s_ctrl), (strs(&["o"]), vec![], vec![]));
    assert!(s_ctrl.is_complete());
    assert_eq!(s_ctrl.incomplete_reasons(), AssocIncompleteReasons::NONE);
}

/// WP-5009 (`spec/ast.md` §29.2): dependent-class allow-list marks any
/// dependent class template, member class, member class template, or enclosing
/// template pattern with base specifiers (`DependentBases`), partial/explicit
/// specializations (`SpecializedTemplate`), or missing definitions
/// (`IncompleteClass`), while base-less unspecialized templates remain unmarked
/// even when ordinary implicit instantiations exist.
#[test]
fn associated_entities_dependent_allowlist_bases_and_specializations() {
    let u = parse(
        "namespace a { struct A {}; }\n\
         namespace n2 { struct Base {}; }\n\
         namespace n9 { struct X {}; template<class T> struct W {}; }\n\
         namespace o {\n\
           template<class T> struct O : n2::Base {};\n\
           template<class T> struct D {\n\
             struct I : n2::Base {};\n\
             template<class U> struct M : n9::X {};\n\
           };\n\
           template<class T> struct DW { struct I : n9::W<T> {}; };\n\
           template<class T> struct S {};\n\
           template<> struct S<int> : n9::X {};\n\
           template<class T> struct SPlain {};\n\
           template<> struct SPlain<int> {};\n\
           template<class T> struct PS {};\n\
           template<class T> struct PS<T*> : n9::X {};\n\
           template<class T> struct BaseOuter : n2::Base { struct I {}; };\n\
           template<class T> struct SpecOuter { struct I {}; };\n\
           template<> struct SpecOuter<int> {};\n\
           template<class T> struct InBody : n2::Base { void f_inbody(const InBody&); };\n\
           template<class T> struct FwdT;\n\
           template<class T> struct P {};\n\
           P<long> p_implicit;\n\
           template<class T> struct Q { struct I {}; template<class U> struct M {}; };\n\
           Q<long> q_implicit;\n\
           Q<long>::M<int> qm_implicit;\n\
         }\n\
         template<class T> void f_allow(\n\
           const o::O<T>&,\n\
           typename o::D<T>::I,\n\
           typename o::D<T>::template M<int>,\n\
           const o::S<T>&,\n\
           const o::SPlain<T>&,\n\
           const o::PS<T>&,\n\
           typename o::DW<T>::I,\n\
           typename o::BaseOuter<T>::I,\n\
           typename o::SpecOuter<T>::I,\n\
           const o::FwdT<T>&,\n\
           const o::P<T>&,\n\
           typename o::Q<T>::I,\n\
           typename o::Q<T>::template M<a::A>\n\
         );\n",
    );

    // Base-having templates/members/enclosing templates -> `DependentBases`.
    for idx in [0, 1, 2, 6, 7] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_allow", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["o"]), vec![], vec![]), "base[{idx}]");
        assert!(s.is_incomplete(), "base[{idx}]");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::DEPENDENT_BASES, "base[{idx}]");
    }
    let s_inbody = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_inbody", 0));
    assert_eq!(u.format_assoc(&s_inbody), (strs(&["o"]), vec![], vec![]));
    assert_eq!(s_inbody.incomplete_reasons(), AssocIncompleteReasons::DEPENDENT_BASES);

    // Specialized templates / enclosing specialized templates -> `SpecializedTemplate`.
    for idx in [3, 4, 5, 8] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_allow", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["o"]), vec![], vec![]), "spec[{idx}]");
        assert!(s.is_incomplete(), "spec[{idx}]");
        assert_eq!(
            s.incomplete_reasons(),
            AssocIncompleteReasons::SPECIALIZED_TEMPLATE,
            "spec[{idx}]"
        );
    }

    // Forward-declared class template -> `IncompleteClass`.
    let s_fwd = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_allow", 9));
    assert_eq!(u.format_assoc(&s_fwd), (strs(&["o"]), vec![], vec![]));
    assert_eq!(s_fwd.incomplete_reasons(), AssocIncompleteReasons::INCOMPLETE_CLASS);

    // Base-less unspecialized controls with implicit instantiations -> unmarked.
    for (idx, exp_ns, exp_cls) in
        [(10, &["o"][..], &[][..]), (11, &["o"][..], &[][..]), (12, &["a", "o"][..], &["A"][..])]
    {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_allow", idx));
        assert_eq!(u.format_assoc(&s), (strs(exp_ns), strs(exp_cls), vec![]), "ctrl[{idx}]");
        assert!(s.is_complete(), "ctrl[{idx}]");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "ctrl[{idx}]");
    }
}

/// WP-5009 (`spec/ast.md` §29.2): explicit member class specializations,
/// explicit member class template specializations, partial/explicit
/// specializations of member class templates, and intermediate explicit member
/// specializations all mark `SpecializedTemplate`.
#[test]
fn associated_entities_dependent_allowlist_member_specializations() {
    let u = parse(
        "namespace n9 { struct X {}; }\n\
         namespace o {\n\
           template<class T> struct E { struct I {}; };\n\
           template<> struct E<int>::I {};\n\
           template<class T> struct EB { struct I {}; };\n\
           template<> struct EB<int>::I : n9::X {};\n\
           template<class T> struct D { template<class U> struct M {}; };\n\
           template<> template<class U> struct D<int>::M : n9::X {};\n\
           template<class T> struct DM { template<class U> struct M {}; };\n\
           template<> template<> struct DM<int>::M<long> : n9::X {};\n\
           template<class T> struct DP { template<class U> struct M {}; };\n\
           template<class T> template<class U> struct DP<T>::M<U*> : n9::X {};\n\
           template<class T> struct C { struct I {}; };\n\
           template<> struct C<int> { struct I {}; };\n\
           template<class T> struct Outer { struct Mid { struct Inner {}; }; };\n\
           template<> struct Outer<int>::Mid {};\n\
         }\n\
         template<class T> void f_memspec(\n\
           typename o::E<T>::I,\n\
           typename o::EB<T>::I,\n\
           typename o::D<T>::template M<long>,\n\
           typename o::DM<T>::template M<long>,\n\
           typename o::DP<T>::template M<long>,\n\
           typename o::C<T>::I,\n\
           typename o::Outer<T>::Mid::Inner\n\
         );\n",
    );

    for idx in 0..=6 {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_memspec", idx));
        assert!(s.is_incomplete(), "f_memspec[{idx}] must be incomplete");
        assert!(
            s.incomplete_reasons().contains(AssocIncompleteReason::SpecializedTemplate),
            "f_memspec[{idx}] must contain SpecializedTemplate, got {:?}",
            s.incomplete_reasons()
        );
    }
}

/// WP-5009 (`spec/ast.md` §29.2): condition (d) of the dependent-class
/// allow-list marks dependent member template-ids (at the leaf or an
/// intermediate NNS step) whenever written arguments omit default template
/// arguments or involve parameter packs / pack expansions, while keeping
/// fully-supplied pack-free member template-ids and top-level class templates
/// with materialized canonical defaults unmarked.
#[test]
fn associated_entities_dependent_allowlist_member_template_defaults_and_packs() {
    let u = parse(
        "namespace n9 {\n\
           struct X {};\n\
           template<class T> struct W {};\n\
           template<class T> struct Z {};\n\
         }\n\
         namespace o {\n\
           template<class T> struct DM {\n\
             template<class U, class V = n9::X> struct M {};\n\
           };\n\
           template<class T> struct DMT {\n\
             template<class U, class V = n9::W<T>> struct M {};\n\
           };\n\
           template<class T> struct DTT {\n\
             template<class U, template<class> class TT = n9::Z> struct M {};\n\
           };\n\
           template<class T> struct DMP {\n\
             template<class U, class... Rest> struct MP {};\n\
           };\n\
           template<class T> struct DMid {\n\
             template<class U, class V = n9::X> struct Mid { struct Inner {}; };\n\
           };\n\
           template<class T, template<class> class TT = n9::Z> struct DT {};\n\
           template<class T, class V = n9::X> struct DTVal {};\n\
         }\n\
         template<class T, class... Ts> void f_def(\n\
           typename o::DM<T>::template M<long>,\n\
           typename o::DMT<T>::template M<long>,\n\
           typename o::DTT<T>::template M<long>,\n\
           typename o::DMP<T>::template MP<long>,\n\
           typename o::DMP<T>::template MP<Ts...>,\n\
           typename o::DMid<T>::template Mid<long>::Inner,\n\
           const o::DTVal<Ts...>&,\n\
           typename o::DM<T>::template M<long, int>,\n\
           typename o::DMid<T>::template Mid<long, int>::Inner,\n\
           const o::DT<T>&\n\
         );\n",
    );

    // Defaulted / variadic dependent member template-ids (leaf & intermediate)
    // and pack-blocked top-level default template-id -> `UnresolvedDependentMember`.
    for idx in 0..=6 {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_def", idx));
        assert_eq!(u.format_assoc(&s), (strs(&["o"]), vec![], vec![]), "f_def[{idx}]");
        assert!(s.is_incomplete(), "f_def[{idx}] must be incomplete");
        assert_eq!(
            s.incomplete_reasons(),
            AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER,
            "f_def[{idx}]"
        );
    }

    // Positive controls: all parameters explicitly supplied (leaf & intermediate)
    // and top-level `DT<T>` with materialized canonical default `TT = n9::Z`.
    for (idx, exp_ns) in [(7, &["o"][..]), (8, &["o"][..]), (9, &["n9", "o"][..])] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_def", idx));
        assert_eq!(u.format_assoc(&s), (strs(exp_ns), vec![], vec![]), "ctrl[{idx}]");
        assert!(s.is_complete(), "ctrl[{idx}] must be complete");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "ctrl[{idx}]");
    }
}

/// WP-5009 (`spec/ast.md` §29.2): direct nested classes, enums, and member
/// templates on known class templates (with no specialization redeclaring the
/// member, even when ordinary implicit instantiations exist) remain exact and
/// unmarked.
#[test]
fn associated_entities_dependent_member_direct_positive_controls() {
    let u = parse(
        "namespace a { struct A {}; }\n\
         namespace wt_ns { template<template<class> class TT, class T> struct WT {}; }\n\
         namespace o {\n\
           template<class T> struct Direct {\n\
             struct I {};\n\
             enum class E { v };\n\
             struct Mid { struct Deep {}; };\n\
             template<class U> struct M {};\n\
           };\n\
           Direct<double> implicit_inst;\n\
           template<class T> struct Box { T v; };\n\
           Box<a::A> concrete_box;\n\
         }\n\
         template<class T> void f_direct(\n\
           typename o::Direct<T>::I,\n\
           typename o::Direct<T>::E,\n\
           typename o::Direct<T>::Mid::Deep,\n\
           typename o::Direct<T>::template M<a::A>,\n\
           wt_ns::WT<o::Direct<T>::template M, T>,\n\
           const o::Box<T>&\n\
         );\n",
    );

    let check = |idx: usize, ns: &[&str], cls: &[&str]| {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type("f_direct", idx));
        assert_eq!(u.format_assoc(&s), (strs(ns), strs(cls), vec![]), "f_direct[{idx}]");
        assert!(s.is_complete(), "f_direct[{idx}] must be complete");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "f_direct[{idx}]");
    };

    check(0, &["o"], &[]);
    check(1, &["o"], &[]);
    check(2, &["o"], &[]);
    check(3, &["a", "o"], &["A"]);
    check(4, &["o", "wt_ns"], &[]);
    check(5, &["o"], &[]);

    let s_box = associated_entities_with_bringers(&u.ast, u.var_type("concrete_box"));
    assert_eq!(u.format_assoc(&s_box), (strs(&["a", "o"]), strs(&["A", "Box"]), vec![]));
    assert!(s_box.is_complete());
}

/// WP-5009 (`spec/ast.md` §29.2): multiple incomplete reasons triggered within
/// one walk are all preserved on `AssocSet::incomplete_reasons()`, and both
/// concrete and dependent complete-set positive controls carry no mark.
#[test]
fn associated_entities_incomplete_combined_reasons_and_complete_controls() {
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let mut deep_dep_ty = String::from("deep::Leaf<T>");
    for _ in 0..40 {
        deep_dep_ty = format!("box::Box<{deep_dep_ty}>");
    }
    let src = format!(
        "namespace box {{ template<class T> struct Box {{}}; }}\n\
         namespace deep {{ template<class T> struct Leaf {{}}; }}\n\
         namespace b {{ template<class T> struct Base {{}}; }}\n\
         namespace d {{ template<class T> struct D : b::Base<T> {{}}; }}\n\
         namespace fwd_ns {{ template<class T> struct FwdTmpl; }}\n\
         namespace dep_b {{ template<class T> struct DepBase : T {{}}; }}\n\
         namespace ok_ns {{\n\
           struct Tag {{}};\n\
           template<class T> struct Outer {{ struct Inner {{}}; }};\n\
         }}\n\
         d::D<long> ok_inst;\n\
         template<class T> void all_reasons(\n\
           void (*)({deep_dep_ty}, decltype(^^int), d::D<int>*,\n\
                    typename fwd_ns::FwdTmpl<T>::Inner, typename dep_b::DepBase<T>::I)\n\
         );\n\
         template<class T> void dep_positive(\n\
           const box::Box<deep::Leaf<T>>&,\n\
           T,\n\
           typename ok_ns::Outer<T>::Inner\n\
         );\n\
         template<class... Ts> void dep_pack_positive(const box::Box<Ts>&...);\n\
         void concrete_positive(const d::D<long>&, int, void (*)(ok_ns::Tag));\n"
    );
    let u = parse_with(&src, "combined.cpp", &opts);

    let s_all = associated_entities_with_bringers(&u.ast, u.fn_param_type("all_reasons", 0));
    assert!(s_all.is_incomplete());
    let expected = AssocIncompleteReasons::DEPTH_LIMIT
        | AssocIncompleteReasons::MISSING_STD_META
        | AssocIncompleteReasons::UNINSTANTIATED_SPECIALIZATION
        | AssocIncompleteReasons::INCOMPLETE_CLASS
        | AssocIncompleteReasons::UNRESOLVED_DEPENDENT_MEMBER;
    assert_eq!(s_all.incomplete_reasons(), expected);
    assert_eq!(
        s_all.incomplete_reasons().iter().collect::<Vec<_>>(),
        vec![
            AssocIncompleteReason::DepthLimit,
            AssocIncompleteReason::MissingStdMeta,
            AssocIncompleteReason::UninstantiatedSpecialization,
            AssocIncompleteReason::IncompleteClass,
            AssocIncompleteReason::UnresolvedDependentMember,
        ]
    );
    // Partial results before each limit are still present.
    assert_eq!(u.format_assoc(&s_all).0, strs(&["box", "d"]));

    // Dependent complete-set positive controls have NO incomplete mark.
    for (fn_name, idx, expected_ns) in [
        ("dep_positive", 0, &["box", "deep"][..]),
        ("dep_positive", 1, &[][..]),
        ("dep_positive", 2, &["ok_ns"][..]),
        ("dep_pack_positive", 0, &["box"][..]),
    ] {
        let s = associated_entities_with_bringers(&u.ast, u.fn_param_type(fn_name, idx));
        assert_eq!(u.format_assoc(&s).0, strs(expected_ns), "{fn_name}[{idx}]");
        assert!(s.is_complete(), "{fn_name}[{idx}]");
        assert_eq!(s.incomplete_reasons(), AssocIncompleteReasons::NONE, "{fn_name}[{idx}]");
    }

    // Concrete complete-set positive controls have NO incomplete mark.
    for (idx, expected_ns) in [(0, &["b", "d"][..]), (1, &[][..]), (2, &["ok_ns"][..])] {
        let s =
            associated_entities_with_bringers(&u.ast, u.fn_param_type("concrete_positive", idx));
        assert_eq!(u.format_assoc(&s).0, strs(expected_ns), "concrete_positive[{idx}]");
        assert!(s.is_complete(), "concrete_positive[{idx}]");
        assert_eq!(
            s.incomplete_reasons(),
            AssocIncompleteReasons::NONE,
            "concrete_positive[{idx}]"
        );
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

/// WP-4168: `VisibilityQuery::namespace_explicit` answers the explicit
/// visibility a declaration inherits from its enclosing namespace openings
/// for both value and type visibility, using the same walk as `lv`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "single TU exercising all namespace_explicit forms together"
)]
fn visibility_namespace_explicit() {
    use kiln_ast::visibility::{Lv, VisKind, VisibilityQuery};
    let unit = parse(
        r#"
        int at_tu();
        namespace a __attribute__((visibility("hidden"))) {
          int f();
          struct S {
            int mem();
            struct Inner {};
          };
          extern "C" { int ext_c(); }
          inline namespace inl { int in_inl(); }
          namespace { int in_anon(); }
          void holder() { static int st = 0; }
        }
        namespace a {
          int g();
        }
        namespace a __attribute__((visibility("default"))) {
          namespace b __attribute__((visibility("hidden"))) {
            int h();
          }
          inline namespace bi __attribute__((visibility("protected"))) {
            int hi();
          }
        }
        #pragma GCC visibility push(hidden)
        namespace c __attribute__((visibility("default"))) {
          int k();
        }
        namespace p {
          int m();
        }
        #pragma GCC visibility pop
        namespace e __attribute__((visibility("default"))) {
          #pragma GCC visibility push(hidden)
          int inner_pragma();
          #pragma GCC visibility pop
        }
        namespace tv __attribute__((type_visibility("protected"))) {
          int tv_val();
          struct TvType {};
        }
        namespace both __attribute__((visibility("hidden"), type_visibility("default"))) {
          int both_val();
          struct BothType {};
        }
        namespace outer __attribute__((visibility("hidden"))) {
          namespace inner_tv __attribute__((type_visibility("default"))) {
            int mix_val();
            struct MixType {};
          }
        }
        "#,
    );
    let ast = &unit.ast;
    let query = VisibilityQuery::new(ast, VisibilityOptions::default());
    let ne = |d: DeclId, kind: VisKind| query.namespace_explicit(d, kind);

    let at_tu = unit.one(DeclKind::Function, "at_tu");
    assert_eq!(ne(at_tu, VisKind::Value), None);
    assert_eq!(ne(at_tu, VisKind::Type), None);

    // First opening of `a` (`visibility("hidden")`) vs plain reopening of `a`.
    let fn_f = unit.one(DeclKind::Function, "f");
    let fn_g = unit.one(DeclKind::Function, "g");
    assert_eq!(ne(fn_f, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(fn_f, VisKind::Type), Some(Visibility::Hidden));
    assert_eq!(ne(fn_g, VisKind::Value), None);
    assert_eq!(ne(fn_g, VisKind::Type), None);

    // Members, nested classes, `extern "C"`, inline & anon namespaces, static locals inside `a`.
    for decl in [
        unit.one(DeclKind::CXXRecord, "S"),
        unit.one(DeclKind::CXXMethod, "mem"),
        unit.one(DeclKind::CXXRecord, "Inner"),
        unit.one(DeclKind::Function, "ext_c"),
        unit.one(DeclKind::Function, "in_inl"),
        unit.one(DeclKind::Function, "in_anon"),
        unit.one(DeclKind::Var, "st"),
    ] {
        assert_eq!(ne(decl, VisKind::Value), Some(Visibility::Hidden), "{decl:?}");
        assert_eq!(ne(decl, VisKind::Type), Some(Visibility::Hidden), "{decl:?}");
    }

    // Innermost attributed namespace wins.
    let fn_h = unit.one(DeclKind::Function, "h");
    let fn_hi = unit.one(DeclKind::Function, "hi");
    let ns_b = unit.one(DeclKind::Namespace, "b");
    let ns_a_first = unit.all("a", |k| k == DeclKind::Namespace)[0];
    assert_eq!(ne(fn_h, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(fn_hi, VisKind::Value), Some(Visibility::Protected));
    // Namespace declarations themselves inherit from enclosing namespaces, not themselves.
    assert_eq!(ne(ns_a_first, VisKind::Value), None);
    assert_eq!(ne(ns_b, VisKind::Value), Some(Visibility::Default));

    // `#pragma GCC visibility` suspended by `c`'s attribute vs active on `p`'s decls.
    let fn_k = unit.one(DeclKind::Function, "k");
    let fn_m = unit.one(DeclKind::Function, "m");
    let inner_p = unit.one(DeclKind::Function, "inner_pragma");
    assert_eq!(ne(fn_k, VisKind::Value), Some(Visibility::Default));
    assert_eq!(query.lv(fn_k), Lv { vis: Visibility::Default, explicit: true });
    assert_eq!(ne(fn_m, VisKind::Value), None);
    assert_eq!(query.lv(fn_m), Lv { vis: Visibility::Hidden, explicit: true });
    assert_eq!(ne(inner_p, VisKind::Value), Some(Visibility::Default));
    assert_eq!(query.lv(inner_p), Lv { vis: Visibility::Hidden, explicit: true });

    // `type_visibility` vs `visibility`.
    let tv_val = unit.one(DeclKind::Function, "tv_val");
    let tv_type = unit.one(DeclKind::CXXRecord, "TvType");
    assert_eq!(ne(tv_val, VisKind::Value), None);
    assert_eq!(ne(tv_val, VisKind::Type), Some(Visibility::Protected));
    assert_eq!(ne(tv_type, VisKind::Value), None);
    assert_eq!(ne(tv_type, VisKind::Type), Some(Visibility::Protected));

    let both_val = unit.one(DeclKind::Function, "both_val");
    let both_type = unit.one(DeclKind::CXXRecord, "BothType");
    assert_eq!(ne(both_val, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(both_val, VisKind::Type), Some(Visibility::Default));
    assert_eq!(ne(both_type, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(both_type, VisKind::Type), Some(Visibility::Default));

    // Nested `type_visibility("default")` inside `visibility("hidden")`.
    let mix_val = unit.one(DeclKind::Function, "mix_val");
    let mix_type = unit.one(DeclKind::CXXRecord, "MixType");
    assert_eq!(ne(mix_val, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(mix_val, VisKind::Type), Some(Visibility::Default));
    assert_eq!(ne(mix_type, VisKind::Value), Some(Visibility::Hidden));
    assert_eq!(ne(mix_type, VisKind::Type), Some(Visibility::Default));

    // Independent of `-fvisibility=hidden` command-line flag.
    let q_hidden = VisibilityQuery::new(ast, opts(Visibility::Hidden, false));
    assert_eq!(q_hidden.namespace_explicit(fn_g, VisKind::Value), None);
    assert_eq!(q_hidden.namespace_explicit(fn_k, VisKind::Value), Some(Visibility::Default));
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
    assert_eq!(ast.is_tu_local(f_x), Some(true));
    assert_eq!(ast.linkage(f_ext), Linkage::External);
    assert_eq!(ast.is_tu_local(f_ext), Some(false));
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
    assert_eq!(ast.is_tu_local(c_x), Some(true));
    assert_eq!(ast.linkage(c_ext), Linkage::External);
    assert_eq!(ast.is_tu_local(c_ext), Some(false));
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
    assert_eq!(ast.is_tu_local(ps_partials[0]), Some(true));
    assert_eq!(ast.linkage(ps_partials[1]), Linkage::External);
    assert_eq!(ast.is_tu_local(ps_partials[1]), Some(false));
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
    assert_eq!(gts.iter().filter(|&&d| ast.is_tu_local(d) == Some(true)).count(), 7);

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
    //    Effective linkage Internal (6): X, Local, block_lam, anon_lam, static_lam, plain_global_lam
    //    Effective linkage External (4): Ext, InlLocal, inl_lam, inline_global_lam
    //    Standard [basic.link]/15 TU-local (3): X, anon_lam, static_lam
    //    (Local, block_lam, plain_global_lam are in non-TU-local owners).
    let gs: Vec<DeclId> =
        u.all("g", is_fn).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(gs.len(), 10);
    assert_eq!(gs.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 6);
    assert_eq!(gs.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 4);
    assert_eq!(gs.iter().filter(|&&d| ast.is_tu_local(d) == Some(true)).count(), 3);
    assert_eq!(gs.iter().filter(|&&d| ast.is_tu_local(d) == Some(false)).count(), 7);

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
    assert_eq!(ast.is_tu_local(anon_class_nttps[0]), Some(true));
}

/// WP-3899: `Ast::is_tu_local` ([basic.link]/15-16) for namespaces, variables,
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
    assert_eq!(ast.is_tu_local(anon_ns), Some(true));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Namespace, "named")), Some(false));

    // Types.
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "AnonS")), Some(true));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Enum, "AnonE")), Some(true));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "ExtS")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Enum, "ExtE")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "PlainLocal")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "InlLocal")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "SInlLocal")), Some(true));

    // Variables.
    assert_eq!(ast.is_tu_local(u.vars("anon_v")[0]), Some(true));
    assert_eq!(ast.is_tu_local(u.vars("stat_v")[0]), Some(true));
    assert_eq!(ast.is_tu_local(u.vars("const_v")[0]), Some(true));
    assert_eq!(ast.is_tu_local(u.vars("ext_const_v")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("inl_const_v")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("ext_v")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("auto_loc")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("stat_loc")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("blk_ext")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("inl_stat_loc")[0]), Some(false));
    assert_eq!(ast.is_tu_local(u.vars("sinl_stat_loc")[0]), Some(true));

    // Closure types via variable types.
    let closure_of = |var: &str| ast.types.as_record(u.var_type(var)).expect("closure record");
    assert_eq!(ast.is_tu_local(closure_of("anon_lam")), Some(true));
    assert_eq!(ast.is_tu_local(closure_of("plain_lam")), Some(false));
    assert_eq!(ast.is_tu_local(closure_of("inl_lam")), Some(false));

    // Non-entities per [basic.link]/15 answer Some(false).
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Field, "fld")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Field, "efld")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::EnumConstant, "ae0")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::EnumConstant, "ee0")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::TypeAlias, "Alias")), Some(false));
    assert_eq!(ast.is_tu_local(u.one(DeclKind::ParmVar, "p")), Some(false));
}

/// WP-3899: strict `[basic.link]/15` TU-locality, independent of `Ast::linkage`.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "single TU exercising every [basic.link]/15 TU-locality case together"
)]
fn is_tu_local_basic_link_15() {
    use kiln_ast::linkage::Linkage;
    let u = parse(
        "namespace {\n\
           struct X {};\n\
           using AnonAlias = int;\n\
           typedef int AnonTD;\n\
           namespace anon_inner {}\n\
         }\n\
         namespace named {\n\
           using ExtAlias = int;\n\
           typedef int ExtTD;\n\
         }\n\
         X ext_x_obj;\n\
         template <class T> X rx(T) { return {}; }\n\
         auto el = []() {};\n\
         static auto il = []() {};\n\
         inline auto inl_el = []() {};\n\
         using LamOutside = decltype([]() {});\n\
         struct { int x; } ext_anon_obj;\n\
         struct Holder { struct { int y; } m; };\n\
         void ext_fn() {\n\
           int autov = 1;\n\
           static int stv = 2;\n\
           struct LocC {};\n\
           enum LocE { le0 };\n\
           auto bloc = []() {};\n\
           using LocAlias = int;\n\
           (void)autov; (void)stv; (void)LocC{}; (void)le0; (void)bloc; (void)sizeof(LocAlias);\n\
         }\n\
         static void int_fn() {\n\
           int iautov = 1;\n\
           static int istv = 2;\n\
           struct ILocC {};\n\
           enum ILocE { ile0 };\n\
           auto ibloc = []() {};\n\
           using ILocAlias = int;\n\
           extern int blk_ext_in_int;\n\
           (void)iautov; (void)istv; (void)ILocC{}; (void)ile0; (void)ibloc;\n\
           (void)sizeof(ILocAlias); (void)blk_ext_in_int;\n\
         }\n\
         int use_r1() { return sizeof(rx(1)); }\n",
    );
    let ast = &u.ast;
    let closure_of = |var: &str| ast.types.as_record(u.var_type(var)).expect("closure record");

    // Locals inside non-TU-local `ext_fn` are NOT TU-local ([basic.link]/15.1.2).
    assert_eq!(ast.is_tu_local(u.vars("autov")[0]), Some(false), "autov in ext_fn");
    assert_eq!(ast.is_tu_local(u.vars("stv")[0]), Some(false), "stv in ext_fn");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "LocC")), Some(false), "LocC in ext_fn");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Enum, "LocE")), Some(false), "LocE in ext_fn");
    assert_eq!(ast.is_tu_local(closure_of("bloc")), Some(false), "lambda in ext_fn");
    assert_eq!(
        ast.is_tu_local(u.one(DeclKind::TypeAlias, "LocAlias")),
        Some(false),
        "alias in ext_fn"
    );

    // Locals inside TU-local `int_fn` ARE TU-local ([basic.link]/15.1.2).
    assert_eq!(ast.is_tu_local(u.vars("iautov")[0]), Some(true), "iautov in int_fn");
    assert_eq!(ast.is_tu_local(u.vars("istv")[0]), Some(true), "istv in int_fn");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::CXXRecord, "ILocC")), Some(true), "ILocC in int_fn");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Enum, "ILocE")), Some(true), "ILocE in int_fn");
    assert_eq!(ast.is_tu_local(closure_of("ibloc")), Some(true), "lambda in int_fn");
    assert_eq!(
        ast.is_tu_local(u.one(DeclKind::TypeAlias, "ILocAlias")),
        Some(true),
        "alias in int_fn"
    );
    // Block-scope `extern` in named/global namespace has external linkage, NOT TU-local.
    assert_eq!(ast.is_tu_local(u.vars("blk_ext_in_int")[0]), Some(false), "blk_ext_in_int");

    // Lambda in initializer of non-TU-local variable `el` is NOT TU-local ([basic.link]/15.2);
    // lambda in initializer of TU-local `il` IS TU-local ([basic.link]/15.1.2);
    // lambda outside class/function/initializer (`LamOutside`) IS TU-local ([basic.link]/15.2).
    assert_eq!(ast.is_tu_local(u.vars("el")[0]), Some(false), "var el");
    assert_eq!(ast.is_tu_local(closure_of("el")), Some(false), "closure of el");
    assert_eq!(ast.linkage(u.vars("el")[0]), Linkage::Internal, "el symbol linkage");
    assert_eq!(ast.is_tu_local(u.vars("il")[0]), Some(true), "var il");
    assert_eq!(ast.is_tu_local(closure_of("il")), Some(true), "closure of il");
    assert_eq!(ast.is_tu_local(closure_of("inl_el")), Some(false), "closure of inl_el");
    assert_eq!(ast.linkage(u.vars("inl_el")[0]), Linkage::External, "inl_el symbol linkage");
    let lam_outside = ast
        .types
        .as_record(
            ast.decls.typedef(u.one(DeclKind::TypeAlias, "LamOutside")).expect("alias").underlying,
        )
        .expect("LamOutside closure");
    assert_eq!(ast.is_tu_local(lam_outside), Some(true), "closure outside class/fn/init");

    // `X ext_x_obj;` and `rx<int>` have external formal linkage (exposures, NOT TU-local),
    // while their effective/symbol linkage is Internal (matching LLVM IR).
    assert_eq!(ast.is_tu_local(u.vars("ext_x_obj")[0]), Some(false), "ext_x_obj");
    assert_eq!(ast.linkage(u.vars("ext_x_obj")[0]), Linkage::Internal, "ext_x_obj symbol linkage");
    let rx_int = u
        .all("rx", DeclKind::is_function)
        .into_iter()
        .find(|&d| ast.spec_info(d).is_some())
        .expect("rx<int>");
    assert_eq!(ast.is_tu_local(rx_int), Some(false), "rx<int>");
    assert_eq!(ast.linkage(rx_int), Linkage::Internal, "rx<int> symbol linkage");

    // Unnamed struct at namespace scope IS TU-local ([basic.link]/15.2), `ext_anon_obj` is NOT.
    let anon_struct = ast.types.as_record(u.var_type("ext_anon_obj")).expect("unnamed struct");
    assert_eq!(ast.is_tu_local(anon_struct), Some(true), "unnamed namespace-scope struct");
    assert_eq!(ast.is_tu_local(u.vars("ext_anon_obj")[0]), Some(false), "ext_anon_obj");
    assert_eq!(
        ast.linkage(u.vars("ext_anon_obj")[0]),
        Linkage::Internal,
        "ext_anon_obj symbol linkage"
    );
    // Unnamed struct inside non-TU-local class-specifier `Holder` is NOT TU-local.
    let holder_field = u.one(DeclKind::Field, "m");
    let inner_anon =
        ast.types.as_record(ast.decls.get(holder_field).ty().expect("field ty")).expect("inner");
    assert_eq!(ast.is_tu_local(inner_anon), Some(false), "unnamed struct inside Holder");

    // Type aliases / typedefs in unnamed namespace ARE TU-local; in named namespace are NOT.
    assert_eq!(ast.is_tu_local(u.one(DeclKind::TypeAlias, "AnonAlias")), Some(true), "AnonAlias");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Typedef, "AnonTD")), Some(true), "AnonTD");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::TypeAlias, "ExtAlias")), Some(false), "ExtAlias");
    assert_eq!(ast.is_tu_local(u.one(DeclKind::Typedef, "ExtTD")), Some(false), "ExtTD");
}

/// WP-3899: reflection template arguments (`^^::`, namespace aliases, type
/// aliases in unnamed namespaces, `DataMemberSpec`, base-specifier
/// relationships).
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "single reflection TU exercising all reflection template-argument linkage forms"
)]
fn linkage_reflection_args() {
    use kiln_ast::linkage::Linkage;
    let opts = ParseOptions { std: Std::Cxx26, reflection: true, ..ParseOptions::default() };
    let u = parse_with(
        "namespace std {\n\
           using __kiln_size_t = decltype(sizeof 0);\n\
           template <class T> struct allocator {\n\
             using value_type = T;\n\
             constexpr allocator() noexcept = default;\n\
             constexpr T* allocate(__kiln_size_t n) { return static_cast<T*>(::operator new(n * sizeof(T))); }\n\
             constexpr void deallocate(T* p, __kiln_size_t) noexcept { ::operator delete(p); }\n\
           };\n\
           template <class T, class A = allocator<T>> class vector {\n\
             T* __begin_ = nullptr;\n\
             T* __end_ = nullptr;\n\
             T* __cap_ = nullptr;\n\
            public:\n\
             using value_type = T;\n\
             using size_type = __kiln_size_t;\n\
             constexpr vector() noexcept = default;\n\
             constexpr ~vector() { if (__begin_) A().deallocate(__begin_, __kiln_size_t(__cap_ - __begin_)); }\n\
             constexpr const T& operator[](size_type i) const noexcept { return __begin_[i]; }\n\
           };\n\
           template <class T>\n\
           struct optional {\n\
             T __val_{};\n\
             bool __engaged_ = false;\n\
             constexpr optional() = default;\n\
             template <class U>\n\
             constexpr optional(U&& v) : __val_(static_cast<U&&>(v)), __engaged_(true) {}\n\
           };\n\
           namespace meta {\n\
             using info = decltype(^^int);\n\
             class access_context {\n\
               consteval access_context(info s, info d) noexcept : __scope_(s), __designating_(d) {}\n\
              public:\n\
               static consteval access_context unchecked() noexcept { return {info(), info()}; }\n\
              private:\n\
               info __scope_;\n\
               info __designating_;\n\
             };\n\
             consteval std::vector<info> bases_of(info r, access_context ctx);\n\
             struct data_member_options {\n\
               struct name_type {\n\
                 bool __u8_ = false;\n\
                 const char8_t* __u8p_ = nullptr;\n\
                 decltype(sizeof 0) __u8n_ = 0;\n\
                 const char* __p_ = nullptr;\n\
                 decltype(sizeof 0) __n_ = 0;\n\
                 consteval name_type(const char* s) : __p_(s), __n_(__builtin_strlen(s)) {}\n\
               };\n\
               std::optional<name_type> name;\n\
               std::optional<int> alignment;\n\
               std::optional<int> bit_width;\n\
               bool no_unique_address = false;\n\
             };\n\
             consteval info data_member_spec(info type, data_member_options options);\n\
           }\n\
         }\n\
         namespace N {}\n\
         namespace al = N;\n\
         using EA = int;\n\
         struct ExtBase {};\n\
         namespace {\n\
           struct X {};\n\
           struct AB {};\n\
           struct AD : ExtBase {};\n\
           using AA = int;\n\
           namespace Hidden {}\n\
           namespace anon_al = N;\n\
         }\n\
         struct D : AB {};\n\
         struct ED : ExtBase {};\n\
         namespace al_hidden = Hidden;\n\
         template <std::meta::info I> int ri() { return 1; }\n\
         int use_ri() {\n\
           constexpr auto dms_int = std::meta::data_member_spec(^^int, {.name = \"a\"});\n\
           constexpr auto dms_x = std::meta::data_member_spec(^^X, {.name = \"b\"});\n\
           constexpr auto b_d_ab = std::meta::bases_of(^^D, std::meta::access_context::unchecked())[0];\n\
           constexpr auto b_ad_ext = std::meta::bases_of(^^AD, std::meta::access_context::unchecked())[0];\n\
           constexpr auto b_ed_ext = std::meta::bases_of(^^ED, std::meta::access_context::unchecked())[0];\n\
           return ri<^^::>() + ri<^^al>() + ri<^^anon_al>() + ri<^^al_hidden>()\n\
                + ri<^^AA>() + ri<^^EA>() + ri<dms_int>() + ri<dms_x>()\n\
                + ri<b_d_ab>() + ri<b_ad_ext>() + ri<b_ed_ext>();\n\
         }\n",
        "t.cpp",
        &opts,
    );
    let mut u = u;
    let specs: Vec<DeclId> = u
        .all("ri", DeclKind::is_function)
        .into_iter()
        .filter(|&d| u.ast.spec_info(d).is_some())
        .collect();
    assert_eq!(specs.len(), 11);
    let want = [
        ("ri<^^::>", Linkage::External, Some(false)),
        ("ri<^^al>", Linkage::External, Some(false)),
        ("ri<^^anon_al>", Linkage::Internal, Some(true)),
        ("ri<^^al_hidden>", Linkage::Internal, Some(true)),
        ("ri<^^AA>", Linkage::Internal, Some(true)),
        ("ri<^^EA>", Linkage::External, Some(false)),
        ("ri<dms_int>", Linkage::External, Some(false)),
        ("ri<dms_x>", Linkage::Internal, Some(true)),
        ("ri<base(D, AB)>", Linkage::Internal, Some(true)),
        ("ri<base(AD, ExtBase)>", Linkage::Internal, Some(true)),
        ("ri<base(ED, ExtBase)>", Linkage::External, Some(false)),
    ];
    for (idx, &(label, exp_link, exp_tu_local)) in want.iter().enumerate() {
        let d = specs[idx];
        assert_eq!(u.ast.linkage(d), exp_link, "{label} linkage");
        assert_eq!(u.ast.is_tu_local(d), exp_tu_local, "{label} is_tu_local");
    }
    // Global namespace (`TranslationUnit`) has External formal and effective linkage.
    let tu = u
        .ast
        .decls
        .ids()
        .find(|&d| u.ast.decls.get(d).kind() == DeclKind::TranslationUnit)
        .expect("TU");
    assert_eq!(u.ast.formal_linkage(tu), Linkage::External, "TU formal_linkage");
    assert_eq!(u.ast.linkage(tu), Linkage::External, "TU linkage");
    // When DMS descriptions are absent from `Ast`, `is_tu_local` returns `None`
    // (unknown) rather than guessing.
    u.ast.reflections.set_dms(Vec::new());
    assert_eq!(u.ast.is_tu_local(specs[6]), None, "ri<dms_int> without DMS table");
    assert_eq!(u.ast.is_tu_local(specs[7]), None, "ri<dms_x> without DMS table");
}

/// WP-3899: static data member closures keep their enclosing class's linkage
/// (and visibility under `-fvisibility=hidden`), and explicit specializations
/// of `static` variable templates keep external linkage unless declared
/// `static` or carrying TU-local arguments.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "single TU exercising static member closures, visibility, and explicit var specs"
)]
fn linkage_static_member_closures_and_explicit_var_specs() {
    use kiln_ast::linkage::Linkage;
    let u = parse_allow_warnings(
        "struct S {\n\
           static inline auto ml = [] { return 1; };\n\
           static constexpr auto cl = [] { return 2; };\n\
         };\n\
         template <class T> struct C {\n\
           template <class U> static int mt(U) { return 1; }\n\
         };\n\
         template <class T> struct TS {\n\
           static inline auto tl = [] { return 3; };\n\
         };\n\
         template <class T> struct Outer {\n\
           template <class U> static inline int vt = 3;\n\
         };\n\
         namespace {\n\
           struct AnonX {};\n\
           struct NS { static inline auto nl = [] { return 4; }; };\n\
         }\n\
         template <class T> int g(T) { return 1; }\n\
         template <class T> static int vt8 = 1;\n\
         template <> int vt8<char> = 2;\n\
         template <class T> static int vt8b = 1;\n\
         template <> static int vt8b<char> = 2;\n\
         template <class T> static int vt8c = 1;\n\
         template <> int vt8c<AnonX> = 2;\n\
         template <class T> static int vt8d = 1;\n\
         int use() {\n\
           return C<decltype(S::ml)>::mt(1)\n\
                + C<decltype(S::cl)>::mt(1)\n\
                + C<decltype(TS<int>::tl)>::mt(1)\n\
                + C<decltype(NS::nl)>::mt(1)\n\
                + Outer<decltype(S::ml)>::vt<int>\n\
                + Outer<decltype(NS::nl)>::vt<int>\n\
                + g(S::ml) + g(NS::nl)\n\
                + vt8<char> + vt8b<char> + vt8c<AnonX> + vt8d<int>;\n\
         }\n",
    );
    let ast = &u.ast;
    let is_var = |k: DeclKind| matches!(k, DeclKind::Var | DeclKind::VarTemplateSpecialization);
    let closure_of = |d: DeclId| {
        ast.types.as_record(ast.decls.get(d).ty().expect("var ty")).expect("closure record")
    };

    let ml = u.vars("ml")[0];
    let cl = u.vars("cl")[0];
    let tl = u
        .vars("tl")
        .into_iter()
        .find(|&d| ast.semantic_parent(d).is_some_and(|p| ast.spec_info(ast.first(p)).is_some()))
        .expect("TS<int>::tl");
    let nl = u.vars("nl")[0];

    assert_eq!(ast.linkage(ml), Linkage::External, "S::ml linkage");
    assert_eq!(ast.is_tu_local(ml), Some(false), "S::ml is_tu_local");
    assert_eq!(ast.is_tu_local(closure_of(ml)), Some(false), "closure(S::ml) is_tu_local");

    assert_eq!(ast.linkage(cl), Linkage::External, "S::cl linkage");
    assert_eq!(ast.is_tu_local(cl), Some(false), "S::cl is_tu_local");
    assert_eq!(ast.is_tu_local(closure_of(cl)), Some(false), "closure(S::cl) is_tu_local");

    assert_eq!(ast.linkage(tl), Linkage::External, "TS<int>::tl linkage");
    assert_eq!(ast.is_tu_local(tl), Some(false), "TS<int>::tl is_tu_local");
    assert_eq!(ast.is_tu_local(closure_of(tl)), Some(false), "closure(TS<int>::tl) is_tu_local");

    assert_eq!(ast.linkage(nl), Linkage::Internal, "NS::nl linkage");
    assert_eq!(ast.is_tu_local(nl), Some(true), "NS::nl is_tu_local");
    assert_eq!(ast.is_tu_local(closure_of(nl)), Some(true), "closure(NS::nl) is_tu_local");

    // Member templates of C<decltype(...)>: 3 External (ml, cl, tl), 1 Internal (nl).
    let mts: Vec<DeclId> = u
        .all("mt", DeclKind::is_function)
        .into_iter()
        .filter(|&d| ast.spec_info(d).is_some())
        .collect();
    assert_eq!(mts.len(), 4);
    assert_eq!(mts.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 3);
    assert_eq!(mts.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);

    // Outer<decltype(...)>::vt<int>: 1 External (ml), 1 Internal (nl).
    let vts: Vec<DeclId> =
        u.all("vt", is_var).into_iter().filter(|&d| ast.spec_info(d).is_some()).collect();
    assert_eq!(vts.len(), 2);
    assert_eq!(vts.iter().filter(|&&d| ast.linkage(d) == Linkage::External).count(), 1);
    assert_eq!(vts.iter().filter(|&&d| ast.linkage(d) == Linkage::Internal).count(), 1);

    // g<decltype(S::ml)> External, g<decltype(NS::nl)> Internal.
    let gs: Vec<DeclId> = u
        .all("g", DeclKind::is_function)
        .into_iter()
        .filter(|&d| ast.spec_info(d).is_some())
        .collect();
    assert_eq!(gs.len(), 2);
    assert_eq!(ast.linkage(gs[0]), Linkage::External, "g<decltype(S::ml)>");
    assert_eq!(ast.linkage(gs[1]), Linkage::Internal, "g<decltype(NS::nl)>");

    // Visibility under `-fvisibility=hidden`: external members/specializations get Hidden,
    // internal `NS::nl` keeps Default.
    let hidden = VisibilityOptions {
        value: Visibility::Hidden,
        ty: Visibility::Hidden,
        ..VisibilityOptions::default()
    };
    assert_eq!(visibility(ast, ml, &hidden), Visibility::Hidden, "vis(S::ml)");
    assert_eq!(visibility(ast, cl, &hidden), Visibility::Hidden, "vis(S::cl)");
    assert_eq!(visibility(ast, tl, &hidden), Visibility::Hidden, "vis(TS<int>::tl)");
    assert_eq!(visibility(ast, gs[0], &hidden), Visibility::Hidden, "vis(g<decltype(S::ml)>)");
    assert_eq!(visibility(ast, nl, &hidden), Visibility::Default, "vis(NS::nl)");

    // Explicit specialization of `static` variable template.
    let var_spec = |name: &str| {
        u.all(name, is_var)
            .into_iter()
            .find(|&d| ast.spec_info(d).is_some())
            .expect("variable template specialization")
    };
    assert_eq!(ast.linkage(var_spec("vt8")), Linkage::External, "vt8<char>");
    assert_eq!(ast.linkage(var_spec("vt8b")), Linkage::Internal, "vt8b<char> (static)");
    assert_eq!(ast.linkage(var_spec("vt8c")), Linkage::Internal, "vt8c<AnonX>");
    assert_eq!(ast.linkage(var_spec("vt8d")), Linkage::Internal, "vt8d<int> (implicit inst)");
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

// ---------------------------------------------------------------------------
// §29.7 Is a variable an inline variable ([dcl.inline], [dcl.constexpr]/1;
// WP-5175).

/// Every form of §29.7: the repro reduced from real code (a base's
/// `constexpr` member named only by a derived class's using-declaration),
/// static data members of a class template (`constexpr`, `inline`, both,
/// neither, an initializer that is ill-formed if instantiated, an
/// out-of-class definition, one written `inline` out of class, one
/// written `constexpr` out of class only, a `constexpr` explicit
/// specialization of a member that is not `constexpr` in class, after and
/// before the class specialization is instantiated), of its
/// member class and of a partial
/// specialization, member variable templates (of a class template and
/// of a class, one `constexpr` on its out-of-class definition only;
/// explicit specializations of one, `constexpr` where the template is not,
/// in a class and in a class template specialization, and not `constexpr`
/// where the template is), explicit specializations of
/// a member, a class-scope explicit specialization of a member variable
/// template, variable templates (a partial and an explicit
/// specialization), a non-template class (one member `constexpr` on its
/// out-of-class definition only) and namespace-scope variables.
/// `@LAZY@` and `@ESPEC@` stand for the C++17-only forms
/// ([`inline_source`]); the `t_*` variables name the template arguments.
const INLINE_FORMS: &str = "char t_char;\n\
long t_long;\n\
int *t_intp;\n\
long *t_longp;\n\
namespace legacy {\n\
template <class T> struct B { static constexpr bool P = false; };\n\
template <class T> struct I : B<T> { using B<T>::P; };\n\
struct H { I<int> v; };\n\
int f(H *h) { return h ? 1 : 0; }\n\
}\n\
template <class T> struct A {\n\
  static constexpr int c = 1;\n\
  static inline int i = 2;\n\
  static inline constexpr int ic = 3;\n\
  static const int k = 4;\n\
@LAZY@  static const int ool;\n\
  struct N { static constexpr int n = 5; static inline int ni = 6; };\n\
  template <class U> static constexpr int mv = sizeof(U);\n\
  template <class U> static inline int mi = 7;\n\
};\n\
template <class T> const int A<T>::ool = 9;\n\
template <class T, class U> struct P { static constexpr int p = 0; };\n\
template <class T> struct P<T, int> { static constexpr int pp = 7; static inline int pi = 8; };\n\
template <class T> struct E { static constexpr int e = 1; static const int q; static inline int r = 3; };\n\
@ESPEC@template <> const int E<int>::q = 20;\n\
template <> int E<int>::r = 30;\n\
template <class T> constexpr int vt = sizeof(T);\n\
template <class T> inline constexpr int vi = sizeof(T);\n\
template <class T> inline int vn = 1;\n\
template <class T> inline constexpr int vi<T *> = 2;\n\
template <> constexpr int vi<char> = 3;\n\
inline int ns_inline = 1;\n\
constexpr int ns_constexpr = 2;\n\
template <class T> struct CS { template <class U> static constexpr int cm = 1; template <> constexpr int cm<int> = 2; };\n\
struct S { static constexpr int s = 1; static const int t = 2; template <class U> static constexpr int smv = 3; };\n\
template <class T> struct OD { static const int x; };\n\
template <class T> inline const int OD<T>::x = 1;\n\
struct NC { static const int y; };\n\
constexpr int NC::y = 2;\n\
template <class T> struct TC { static const int x; };\n\
template <class T> constexpr int TC<T>::x = 1;\n\
struct M { template <class U> static const int m; };\n\
template <class U> constexpr int M::m = 1;\n\
template <class T> struct AM { template <class U> static const int m; };\n\
template <class T> template <class U> constexpr int AM<T>::m = 1;\n\
struct MR2 { template <class U> static constexpr int m = 1; template <class U> static const int m<U *>; };\n\
template <class U> constexpr int MR2::m<U *> = 2;\n\
template <class T> struct AR2 { template <class U> static constexpr int m = 1; template <class U> static const int m<U *>; };\n\
template <class T> template <class U> constexpr int AR2<T>::m<U *> = 2;\n\
using MR2Decl = decltype(MR2::m<long *>);\n\
using AR2Decl = decltype(AR2<long>::m<long *>);\n\
struct MR3 { template <class U> static const int m; template <class U> static constexpr int m<U *> = 2; };\n\
template <class T> struct AR3 { template <class U> static const int m; template <class U> static constexpr int m<U *> = 2; };\n\
struct MR4 { template <class U> static constexpr int m = 1; };\n\
template <class U> constexpr int MR4::m<U *> = 2;\n\
struct MR5 { template <class U> static const int m; };\n\
template <class U> constexpr int MR5::m<U *> = 2;\n\
template <class T> struct AR4 { template <class U> static constexpr int m = 1; };\n\
template <class T> template <class U> constexpr int AR4<T>::m<U *> = 2;\n\
using PartialDecls = decltype(MR3::m<long *> + AR3<long>::m<long *> + MR4::m<long *> + MR5::m<long *> + AR4<long>::m<long *>);\n\
template <class T> struct TC2 { static const int x; };\n\
TC2<char> early;\n\
template <> constexpr int TC2<char>::x = 5;\n\
template <class T> struct TC3 { static const int x; };\n\
template <> constexpr int TC3<char>::x = 6;\n\
struct XS { template <class U> static const int m; };\n\
template <> constexpr int XS::m<int> = 5;\n\
template <class T> struct XAS { template <class U> static const int m; };\n\
template <> template <> constexpr int XAS<int>::m<char> = 5;\n\
struct XS3 { template <class U> static constexpr int m = 1; };\n\
template <> const int XS3::m<int> = 2;\n\
A<int> a;\n\
A<int>::N an;\n\
P<char, int> pc;\n\
E<int> ei;\n\
CS<char> cs;\n\
OD<int> od;\n\
TC<int> tc;\n\
using Decl = decltype(vt<long> + vi<long> + vn<long> + vi<int *> + A<int>::mv<long> + A<int>::mi<long> + S::smv<long> + M::m<long> + AM<int>::m<char>);\n";

/// [`INLINE_FORMS`]'s initializers instantiated: every member and
/// specialization read (`lazy` aside).
const INLINE_USES: &str = "int use() {\n\
  return legacy::I<int>::P + A<int>::c + A<int>::i + A<int>::ic + A<int>::k + A<int>::ool\n\
    + A<int>::N::n + A<int>::N::ni + A<int>::mv<char> + A<int>::mi<char> + P<char, int>::pp\n\
    + P<char, int>::pi + E<int>::e + E<int>::q + E<int>::r + vt<char> + vi<short> + vn<char>\n\
    + vi<long *> + vi<char> + ns_inline + ns_constexpr + S::s + S::t + S::smv<char> + CS<long>::cm<int>\n\
    + OD<int>::x + NC::y + TC<int>::x + M::m<int> + AM<int>::m<char> + TC2<char>::x + TC3<char>::x\n\
    + XS::m<int> + XAS<int>::m<char> + XS3::m<int> + MR2::m<int *> + AR2<int>::m<int *>\n\
    + MR3::m<int *> + AR3<int>::m<int *> + MR4::m<int *> + MR5::m<int *> + AR4<int>::m<int *>;\n\
}\n";

/// [`INLINE_FORMS`] in mode `std`, with [`INLINE_USES`] when `uses`. The
/// C++17-only forms: a `constexpr` member whose initializer is ill-formed
/// if instantiated (C++14 instantiates it with the class), and an explicit
/// specialization of a `constexpr` member initialized in its class (a
/// second initializer in C++14).
fn inline_source(std: Std, uses: bool) -> String {
    let cxx17 = std >= Std::Cxx17;
    let lazy = if cxx17 { "  static constexpr int lazy = T::missing;\n" } else { "" };
    let espec = if cxx17 { "template <> constexpr int E<int>::e = 10;\n" } else { "" };
    let mut s = INLINE_FORMS.replace("@LAZY@", lazy).replace("@ESPEC@", espec);
    if uses {
        s.push_str(INLINE_USES);
    }
    s
}

/// The `Ast` of `src` under `std` and `-fclang-compat=<compat>`; warnings
/// (C++17 extensions in C++14) are allowed, errors are not.
fn parse_mode(src: &str, std: Std, compat: u32) -> Unit {
    let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
    let i = Arc::new(Interner::new());
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(Arch::X86_64);
    let ast = parse_file(&sm, &i, file, &engine, target, &opts);
    let errors: Vec<String> =
        sink.take().into_iter().filter(|d| d.level >= Level::Error).map(|d| d.message).collect();
    assert!(errors.is_empty(), "{std:?} compat {compat}: unexpected errors: {errors:?}");
    drop(engine);
    Unit { ast, i }
}

/// Every (mode, compat, initializers instantiated) the §29.7 tests run.
fn inline_configs() -> Vec<(Std, u32, bool)> {
    let mut v = Vec::new();
    for std in [Std::Cxx14, Std::Cxx17] {
        for compat in [19, 22] {
            for uses in [false, true] {
                v.push((std, compat, uses));
            }
        }
    }
    v
}

/// One variable declaration of a §29.7 unit.
struct InlineRow {
    decl: DeclId,
    label: String,
    bits: bool,
    query: bool,
    init: bool,
}

impl Unit {
    /// `n`'s label in a §29.7 row: its context's name, `::`, its own
    /// name, the first template argument of a specialization (named by
    /// the `t_*` variable of that type, `?` for another), and ` (redecl)`
    /// for a declaration that is not the first.
    fn inline_label(&self, v: DeclId) -> String {
        let ctx = self.ast.decls.get(v).ctx().map(|c| self.name(c)).unwrap_or_default();
        let mut s = format!("{ctx}::{}", self.name(v));
        if let Some((_, info)) = self.ast.spec_info(self.ast.first(v)) {
            let arg = self.ast.types.args(info.args).first().and_then(|a| match a.view() {
                ArgView::Type(t) => {
                    let t = self.ast.types.canonical(t);
                    ["t_char", "t_long", "t_intp", "t_longp"]
                        .into_iter()
                        .find(|n| self.ast.types.canonical(self.var_type(n)) == t)
                        .map(|n| n.trim_start_matches("t_").to_owned())
                }
                _ => None,
            });
            let _ = write!(s, "<{}>", arg.unwrap_or_else(|| "?".to_owned()));
        }
        if self.ast.first(v) != v {
            s.push_str(" (redecl)");
        }
        s
    }

    /// Whether `d` sits in a template pattern: a class template's or a
    /// partial specialization's (a class's or a variable's).
    fn in_template_pattern(&self, d: DeclId) -> bool {
        use kiln_ast::decl::TemplLinkKind;
        let partial = |x: DeclId| {
            matches!(self.ast.templ_link(x).get(), Some((TemplLinkKind::PartialSpecialization, _)))
        };
        if partial(d) {
            return true;
        }
        let mut c = self.ast.decls.get(d).ctx();
        while let Some(x) = c {
            if self.ast.decls.get(x).kind() != DeclKind::CXXRecord {
                return false;
            }
            if self.ast.described_template(x).is_some() || partial(x) {
                return true;
            }
            c = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// Whether `v` was instantiated rather than written: an implicit or
    /// explicit instantiation of a class template's member or of a
    /// variable template, a specialization instantiated from a class-scope
    /// explicit specialization, or the pattern of a member variable
    /// template of a class template specialization.
    fn is_instantiated_decl(&self, v: DeclId) -> bool {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(v);
        let written = |k: SpecKind| k == SpecKind::ExplicitSpecialization;
        if let Some((_, m)) = self.ast.member_spec_info(first) {
            return !written(m.kind);
        }
        if self.ast.spec_info(first).is_some() {
            return self.ast.instantiated_from(first).is_some_and(|p| p != first);
        }
        self.ast.described_template(first).and_then(|t| self.ast.instantiated_from(t)).is_some()
    }

    /// Every variable declaration of the unit.
    fn inline_rows(&self) -> Vec<InlineRow> {
        self.ast
            .decls
            .ids()
            .filter(|&d| {
                matches!(
                    self.ast.decls.get(d).kind(),
                    DeclKind::Var | DeclKind::VarTemplateSpecialization
                )
            })
            .map(|d| {
                let x = self.ast.decls.var(d).expect("a variable");
                InlineRow {
                    decl: d,
                    label: self.inline_label(d),
                    bits: x.spec.is_inline(),
                    query: self.ast.is_inline_variable(d),
                    init: x.init.is_some(),
                }
            })
            .collect()
    }
}

/// The declarations outside template patterns that are inline variables
/// in mode `std` ([dcl.inline]/1, [dcl.constexpr]/1 from C++17): written
/// `inline`, or `constexpr` static data members from C++17, in every
/// form of [`INLINE_FORMS`]. Every other declaration of its rows is not;
/// among them `NC::y`, `TC::x`, `M::m`, `AM::m` and their
/// specializations, `TC2<char>::x` and `TC3<char>::x`, whose first
/// declaration is not `constexpr` (CWG 2531).
fn inline_expected(std: Std) -> Vec<&'static str> {
    let mut v = vec![
        // Written `inline` (a C++17 extension in C++14).
        "A::i",
        "A::ic",
        "N::ni",
        "P::pi",
        "A::mi",
        "A::mi<long>",
        "A::mi<char>",
        "::vi",
        "::vn",
        "::vi<long>",
        "::vn<long>",
        "::vi<intp>",
        "::vi<longp>",
        "::vi<?>",
        "::vn<char>",
        "::ns_inline",
        // The instantiated out-of-class definition of a member written
        // `inline` there; its in-class declaration is not inline.
        "OD::x (redecl)",
    ];
    if std >= Std::Cxx17 {
        v.extend([
            "B::P",
            "A::c",
            "A::lazy",
            "N::n",
            "P::pp",
            "A::mv",
            "A::mv<long>",
            "A::mv<char>",
            "E::e (redecl)",
            "S::s",
            "S::smv",
            "S::smv<long>",
            "S::smv<char>",
            "MR2::m",
            "AR2::m",
            "MR3::m<intp>",
            "MR3::m<longp>",
            "AR3::m<intp>",
            "AR3::m<longp>",
            "MR4::m",
            "MR4::m<intp>",
            "MR4::m<longp>",
            "MR5::m<intp>",
            "MR5::m<longp>",
            "AR4::m",
            "AR4::m<intp>",
            "AR4::m<longp>",
            "CS::cm",
            "CS::cm<?>",
            // Explicit specializations of a variable template, their own
            // first declarations.
            "XS::m<?>",
            "XAS::m<char>",
            "XS3::m",
        ]);
    }
    v
}

/// spec/ast.md §29.7 (WP-5175): `Ast::is_inline_variable` for every form,
/// at C++14 and C++17, `-fclang-compat=19` and `22`, with the members'
/// and specializations' initializers instantiated (`INLINE_USES`) and
/// without. Rows in template patterns are left to the consistency sweep.
#[test]
fn inline_variable_query_forms() {
    for (std, compat, uses) in inline_configs() {
        let u = parse_mode(&inline_source(std, uses), std, compat);
        let expected = inline_expected(std);
        let mut seen = Vec::new();
        for r in u.inline_rows().into_iter().filter(|r| !u.in_template_pattern(r.decl)) {
            let want = expected.contains(&r.label.as_str());
            assert_eq!(
                r.query, want,
                "{std:?} compat {compat} uses {uses}: {} (bits {}, init {})",
                r.label, r.bits, r.init
            );
            seen.push(r.label);
        }
        // Each form is reached, the repro's member as an instantiation.
        let mut must = vec![
            "B::P",
            "A::c",
            "A::i",
            "A::ic",
            "A::k",
            "A::ool",
            "N::n",
            "N::ni",
            "P::pp",
            "P::pi",
            "A::mv",
            "A::mi",
            "A::mv<long>",
            "A::mi<long>",
            "E::e",
            "E::q",
            "E::r",
            "E::q (redecl)",
            "E::r (redecl)",
            "::vt<long>",
            "::vi<long>",
            "::vn<long>",
            "::vi<intp>",
            "::vi<char>",
            "::ns_inline",
            "::ns_constexpr",
            "S::s",
            "S::t",
            "S::smv<long>",
            "CS::cm",
            "CS::cm<?>",
            "OD::x",
            "NC::y",
            "NC::y (redecl)",
            "TC::x",
            "M::m",
            "M::m (redecl)",
            "M::m<long>",
            "AM::m",
            "AM::m<char>",
            "MR2::m<longp>",
            "AR2::m<longp>",
            "MR3::m<longp>",
            "AR3::m<longp>",
            "MR4::m<longp>",
            "MR5::m<longp>",
            "AR4::m<longp>",
            "TC2::x",
            "TC2::x (redecl)",
            "TC3::x",
            "TC3::x (redecl)",
            "XS::m",
            "XS::m<?>",
            "XAS::m",
            "XAS::m<char>",
            "XS3::m",
            "XS3::m<?>",
        ];
        if std >= Std::Cxx17 {
            must.extend(["A::lazy", "E::e (redecl)"]);
        }
        if uses {
            must.extend([
                "A::ool (redecl)",
                "A::mv<char>",
                "::vt<char>",
                "::vi<?>",
                "::vi<longp>",
                "::vn<char>",
                "OD::x (redecl)",
                "TC::x (redecl)",
                "M::m<?>",
                "MR2::m<intp>",
                "AR2::m<intp>",
                "MR3::m<intp>",
                "AR3::m<intp>",
                "MR4::m<intp>",
                "MR5::m<intp>",
                "AR4::m<intp>",
            ]);
        }
        for m in must {
            assert!(seen.iter().any(|l| l == m), "{std:?} compat {compat} uses {uses}: no row {m}");
        }
    }
}

/// The instantiated declaration of `name` in `ctx` (the specialization's
/// in-class member, the first declaration).
fn inline_member(u: &Unit, ctx: &str, name: &str) -> DeclId {
    let v: Vec<DeclId> = u
        .vars(name)
        .into_iter()
        .filter(|&d| {
            u.ast.first(d) == d
                && !u.in_template_pattern(d)
                && u.ast.decls.get(d).ctx().is_some_and(|c| u.name(c) == ctx)
        })
        .collect();
    assert_eq!(v.len(), 1, "{ctx}::{name}: {v:?}");
    v[0]
}

/// The repro reduced from real code: `B<int>::P`, named only by the
/// derived class's using-declaration, is an inline variable from C++17
/// while its initializer stays uninstantiated and its bits follow clang
/// (no `inline` until then). Reading the value (the control) instantiates
/// the initializer, and bits and query agree. An initializer that would be
/// ill-formed (`T::missing`) is never instantiated by the query. C++14:
/// not inline, the initializer instantiated with the class.
#[test]
fn inline_variable_repro_lazy_initializer() {
    const REPRO: &str = "namespace legacy {\n\
template <class T> struct B { static constexpr bool P = false; };\n\
template <class T> struct I : B<T> { using B<T>::P; };\n\
struct H { I<int> v; };\n\
int f(H *h) { return h ? 1 : 0; }\n\
}\n\
int main() { return legacy::f(nullptr); }\n";
    const LAZY: &str = "template <class T> struct L {\n\
  static constexpr int lazy = T::missing;\n\
  static inline int w = T::missing2;\n\
};\n\
L<int> l;\n";
    let var = |u: &Unit, d: DeclId| *u.ast.decls.var(d).expect("a variable");
    for compat in [19, 22] {
        let u = parse_mode(&format!("{REPRO}{LAZY}"), Std::Cxx17, compat);
        let p = inline_member(&u, "B", "P");
        assert!(var(&u, p).spec.is_constexpr());
        assert!(!var(&u, p).spec.is_inline(), "compat {compat}: the bits follow clang");
        assert!(var(&u, p).init.is_none(), "compat {compat}: initializer not instantiated");
        assert!(u.ast.is_inline_variable(p), "compat {compat}: [dcl.constexpr]/1");
        for n in ["lazy", "w"] {
            let d = inline_member(&u, "L", n);
            assert!(!var(&u, d).spec.is_inline(), "compat {compat}: L<int>::{n} bits");
            assert!(u.ast.is_inline_variable(d), "compat {compat}: L<int>::{n}");
            assert!(var(&u, d).init.is_none(), "compat {compat}: L<int>::{n} stays lazy");
        }
        assert!(var(&u, p).init.is_none(), "compat {compat}: the query instantiated nothing");

        // The control: reading the value instantiates the initializer,
        // which brings `inline` (implied) with it.
        let c = REPRO.replace("return h ? 1 : 0;", "return h && I<int>::P;");
        let c = parse_mode(&c, Std::Cxx17, compat);
        let p = inline_member(&c, "B", "P");
        let x = var(&c, p);
        assert!(x.init.is_some() && x.spec.is_inline() && x.spec.is_inline_implied());
        assert!(c.ast.is_inline_variable(p), "compat {compat}: control");

        // C++14: not inline; the initializer is instantiated with the
        // class, as clang does.
        let u = parse_mode(REPRO, Std::Cxx14, compat);
        let p = inline_member(&u, "B", "P");
        let x = var(&u, p);
        assert!(x.init.is_some() && !x.spec.is_inline());
        assert!(!u.ast.is_inline_variable(p), "compat {compat}: C++14");
    }
}

/// The query agrees with `VarSpec::is_inline` on every variable declaration
/// of every §29.7 unit (template patterns included) wherever the
/// initializer was instantiated or the declaration was written rather than
/// instantiated; it never says no where the bits say inline; and where they
/// differ, the declaration is an instantiation without its initializer.
///
/// Two deliberate differences, pinned, where from C++17 the bits make a
/// declaration inline, as clang 19 and 22 and GCC do, and the standard does
/// not, since the entity's first declaration is not `constexpr`
/// ([dcl.constexpr]/1, CWG 2531); the query follows the standard. First, a
/// member `constexpr` on its out-of-class definition only (`NC::y`, `M::m`,
/// the pattern and instantiated definitions of `TC`, the pattern definition
/// of `AM`, and the partial specialization definitions of `MR2` and `AR2`)
/// and the specializations of such a member variable template (`M::m<long>`,
/// `AM<int>::m<char>`, even with the initializer not instantiated). Second,
/// a `constexpr` explicit specialization of a member whose in-class
/// declaration is not `constexpr` (`TC2<char>::x`, instantiated before it
/// is specialized, and `TC3<char>::x`).
///
/// The instantiated out-of-class definition of `OD<int>::x` (written
/// `inline` only on the out-of-class definition) now carries `inline` from
/// its pattern definition (WP-5190), so bits and query agree there too.
#[test]
fn inline_variable_query_matches_bits() {
    let mut differ = 0;
    let mut cwg2531 = 0;
    let mut partial_specialization = 0;
    let mut explicit_spec = 0;
    for (std, compat, uses) in inline_configs() {
        let u = parse_mode(&inline_source(std, uses), std, compat);
        for r in u.inline_rows() {
            let at = format!("{std:?} compat {compat} uses {uses}: {}", r.label);
            let pattern = u.in_template_pattern(r.decl);
            if let Some((owner, arg)) = r.label.split_once("::m")
                && matches!(owner, "MR2" | "AR2" | "MR3" | "AR3" | "MR4" | "MR5" | "AR4")
                && matches!(arg, "<intp>" | "<longp>")
            {
                let (_, spec) = u.ast.spec_info(r.decl).expect("variable specialization");
                assert!(u.ast.partial_spec_info(spec.from).is_some(), "{at}: selected partial");
                let cxx17 = std >= Std::Cxx17;
                let constexpr_first = !matches!(owner, "MR2" | "AR2");
                assert_eq!(r.query, cxx17 && constexpr_first, "{at}: first declaration of partial");
                if r.init || !constexpr_first {
                    assert_eq!(r.bits, cxx17, "{at}: stored bits");
                }
                assert_eq!(r.init, arg == "<intp>", "{at}: initializer");
                partial_specialization += usize::from(cxx17);
                continue;
            }
            let later = matches!(
                r.label.as_str(),
                "NC::y (redecl)"
                    | "TC::x (redecl)"
                    | "M::m (redecl)"
                    | "M::m<long>"
                    | "M::m<?>"
                    | "AM::m<char>"
            ) || (r.label == "AM::m (redecl)" && pattern)
                || (matches!(r.label.as_str(), "MR2::m (redecl)" | "AR2::m (redecl)")
                    && u.ast.partial_spec_info(u.ast.first(r.decl)).is_some());
            let explicit = matches!(r.label.as_str(), "TC2::x (redecl)" | "TC3::x (redecl)");
            if later || explicit {
                // `constexpr` only after a first declaration that is not:
                // inline in clang's bits from C++17, not by the standard
                // (CWG 2531).
                let cxx17 = std >= Std::Cxx17;
                assert!(!r.query && r.bits == cxx17, "{at}: CWG 2531 moved");
                if cxx17 && explicit {
                    explicit_spec += 1;
                } else if cxx17 {
                    cwg2531 += 1;
                }
                continue;
            }
            assert!(!r.bits || r.query, "{at}: inline bits, query false");
            if r.init || !u.is_instantiated_decl(r.decl) {
                assert_eq!(
                    r.query,
                    r.bits,
                    "{at}: init {} instantiated {}",
                    r.init,
                    u.is_instantiated_decl(r.decl)
                );
            } else if r.query != r.bits {
                differ += 1;
            }
        }
    }
    // The sweep reached the declarations the query exists for.
    assert!(differ > 0);
    // In every C++17 unit: the definitions of NC::y and M::m and the
    // pattern definitions of TC and AM (16), instantiated TC<int>::x where
    // read (2), partial definitions for MR2 and AR2 (8), M::m<long> and
    // AM<int>::m<char> (8), and M::m<int> where read (2).
    assert_eq!(cwg2531, 36);
    // Seven selected partial specializations named in every C++17 unit, plus
    // seven more with instantiated initializers in the units that read them.
    assert_eq!(partial_specialization, 42);
    // TC2<char>::x and TC3<char>::x in every C++17 unit.
    assert_eq!(explicit_spec, 8);
}

/// Source covering out-of-class `inline` and `constexpr` static data member
/// definitions (WP-5190).
const OUT_OF_LINE_STATIC_MEMBER_SRC: &str = "template <class T> struct OD { static const int x_od; };\n\
template <class T> inline const int OD<T>::x_od = 1;\n\
template <class T> struct TC { static const int x_tc; };\n\
template <class T> constexpr int TC<T>::x_tc = 1;\n\
template <class T> struct TIC { static const int x_tic; };\n\
template <class T> inline constexpr int TIC<T>::x_tic = 1;\n\
template <class T> struct B { static constexpr int x_b = 1; };\n\
template <class T> constexpr int B<T>::x_b;\n\
template <class T> struct Outer {\n\
  struct Inner { static const int x_in_inl; static const int x_in_ce; };\n\
};\n\
template <class T> inline const int Outer<T>::Inner::x_in_inl = 3;\n\
template <class T> constexpr int Outer<T>::Inner::x_in_ce = 4;\n\
template <class T> struct PS { static const int x_ps; static const int y_ps; };\n\
template <class T> struct PS<T *> { static const int x_ps; static const int y_ps; };\n\
template <class T> inline const int PS<T *>::x_ps = 5;\n\
template <class T> constexpr int PS<T *>::y_ps = 6;\n\
template <> const int OD<char>::x_od = 2;\n\
template <> constexpr int TC<char>::x_tc = 2;\n\
struct Pair { int a; int b; };\n\
template <class T> struct SP { static const Pair x_sp; };\n\
template <class T> constexpr Pair SP<T>::x_sp = {sizeof(T), 2};\n\
template const Pair SP<int>::x_sp;\n\
static_assert(TC<long>::x_tc == 1, \"\");\n\
static_assert(TIC<int>::x_tic == 1, \"\");\n\
static_assert(Outer<int>::Inner::x_in_ce == 4, \"\");\n\
static_assert(PS<int *>::y_ps == 6, \"\");\n\
static_assert(SP<int>::x_sp.a == sizeof(int) && SP<int>::x_sp.b == 2, \"\");\n\
int use() {\n\
  return OD<int>::x_od + TC<long>::x_tc + TIC<int>::x_tic + B<int>::x_b\n\
    + Outer<int>::Inner::x_in_inl + Outer<int>::Inner::x_in_ce\n\
    + PS<int *>::x_ps + PS<int *>::y_ps + OD<char>::x_od + TC<char>::x_tc;\n\
}\n\
const int *take_b() { return &B<int>::x_b; }\n";

/// WP-5190: an instantiated out-of-class static data member definition
/// carries `inline` (written vs `inline_implied`) and `constexpr` from its
/// out-of-class pattern definition as well as its in-class declaration,
/// matching clang 19 and 22 in AST dumps, specifier bits, constant
/// evaluation, and diagnostics.
#[test]
fn static_member_out_of_line_inline_constexpr_bits() {
    let find_out_of_line = |u: &Unit, name: &str, explicit_spec: bool| -> DeclId {
        let mut found: Vec<DeclId> = u
            .vars(name)
            .into_iter()
            .filter(|&d| {
                !u.in_template_pattern(d)
                    && u.ast.first(d) != d
                    && !u.ast.is_in_class_static(d)
                    && !u.ast.decls.get(d).misc().expl_inst_directive()
                    && (u.ast.instantiated_from(d).is_none()) == explicit_spec
            })
            .collect();
        assert_eq!(found.len(), 1, "{name} (explicit_spec={explicit_spec}): {found:?}");
        found.pop().unwrap()
    };

    for std in [Std::Cxx14, Std::Cxx17] {
        let cxx17 = std >= Std::Cxx17;
        for compat in [19, 22] {
            let u = parse_mode(OUT_OF_LINE_STATIC_MEMBER_SRC, std, compat);
            let dump = kiln_ast::dump::dump_to_string(
                &u.ast,
                &kiln_ast::dump::DumpOptions {
                    ids: true,
                    ..kiln_ast::dump::DumpOptions::default()
                },
            );
            let spec_of = |d: DeclId| {
                let s = u.ast.decls.var(d).unwrap().spec;
                (
                    s.is_inline(),
                    s.is_inline_implied(),
                    s.is_constexpr(),
                    u.ast.is_inline_variable(d),
                )
            };
            let dump_line = |d: DeclId| -> &str {
                let needle = format!("VarDecl #d{} ", d.index());
                dump.lines()
                    .find(|l| l.contains(&needle))
                    .unwrap_or_else(|| panic!("{std:?} compat {compat}: missing `{needle}`"))
            };

            // (a)-(f) Instantiated & explicitly specialized out-of-line definitions.
            for (name, explicit_spec, want) in [
                ("x_od", false, (true, false, false, true)),
                ("x_tc", false, (cxx17, cxx17, true, false)),
                ("x_tic", false, (true, false, true, true)),
                ("x_in_inl", false, (true, false, false, true)),
                ("x_in_ce", false, (cxx17, cxx17, true, false)),
                ("x_ps", false, (true, false, false, true)),
                ("y_ps", false, (cxx17, cxx17, true, false)),
                ("x_sp", false, (cxx17, cxx17, true, false)),
                ("x_od", true, (false, false, false, false)),
                ("x_tc", true, (cxx17, cxx17, true, false)),
            ] {
                let d = find_out_of_line(&u, name, explicit_spec);
                assert_eq!(
                    spec_of(d),
                    want,
                    "{std:?} compat {compat}: {name} (es={explicit_spec})"
                );
            }

            // (g) C++14 redundant out-of-line definition of in-class `constexpr` member.
            if !cxx17 {
                let b = find_out_of_line(&u, "x_b", false);
                assert_eq!(spec_of(b), (false, false, true, false));
            }

            // (h) In-class declarations stay non-inline; AST dump matches clang 19 & 22.
            let od = find_out_of_line(&u, "x_od", false);
            let tc = find_out_of_line(&u, "x_tc", false);
            let tic = find_out_of_line(&u, "x_tic", false);
            assert_eq!(spec_of(u.ast.first(od)), (false, false, false, false));
            assert_eq!(spec_of(u.ast.first(tc)), (false, false, false, false));
            let tc_want = if cxx17 {
                " x_tc 'const int' inline constexpr cinit value=1"
            } else {
                " x_tc 'const int' constexpr cinit value=1"
            };
            for (d, suffix) in [
                (od, " x_od 'const int' inline cinit"),
                (u.ast.first(od), " x_od 'const int' static"),
                (tc, tc_want),
                (u.ast.first(tc), " x_tc 'const int' static"),
                (tic, " x_tic 'const int' inline constexpr cinit value=1"),
            ] {
                assert!(
                    dump_line(d).ends_with(suffix),
                    "{std:?} compat {compat}: expected `{suffix}` in `{}`",
                    dump_line(d)
                );
            }
        }
    }
}

/// WP-5190 (`[dcl.constexpr]/6`, `[dcl.constexpr]/10`, `[temp.inst]`):
/// non-constant initializers (non-dependent and dependent) and non-literal
/// types on out-of-class `constexpr` static data member definitions are
/// diagnosed at instantiation time, matching clang 19 and 22 in C++14 and
/// C++17.
#[test]
fn static_member_out_of_line_constexpr_non_constant_error() {
    const NON_CONST: &str = "int rt();\n\
template <class T> struct Bad { static const int x; };\n\
template <class T> constexpr int Bad<T>::x = rt();\n\
int g() { return Bad<int>::x; }\n";
    const DEP_NON_CONST: &str = "template <class T> struct E { static const int x; };\n\
template <class T> constexpr int E<T>::x = T::f();\n\
struct A { static int f(); };\n\
int use() { return E<A>::x; }\n";
    const NON_LITERAL: &str = "template <class T> struct E3 { static const T n; };\n\
template <class T> constexpr T E3<T>::n = T();\n\
struct NL { NL(); };\n\
const NL *p = &E3<NL>::n;\n";

    let cases = [
        ("non_const", NON_CONST, "constexpr variable", "constant expression"),
        ("dep_non_const", DEP_NON_CONST, "constexpr variable", "constant expression"),
        ("non_literal", NON_LITERAL, "constexpr variable", "non-literal type"),
    ];
    for std in [Std::Cxx14, Std::Cxx17] {
        for compat in [19, 22] {
            for (tag, src, needle1, needle2) in cases {
                let opts = ParseOptions { std, clang_compat: compat, ..ParseOptions::default() };
                let i = Arc::new(Interner::new());
                let sm = SourceManager::new();
                let file = sm.add_virtual("bad.cpp", src.to_owned()).expect("location space");
                let sink = MemorySink::new();
                let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
                let target = Target::for_arch(Arch::X86_64);
                let _ = parse_file(&sm, &i, file, &engine, target, &opts);
                let errors: Vec<String> = sink
                    .take()
                    .into_iter()
                    .filter(|d| d.level >= Level::Error)
                    .map(|d| d.message)
                    .collect();
                assert!(
                    errors.iter().any(|e| e.contains(needle1) && e.contains(needle2)),
                    "{tag} {std:?} compat {compat}: expected `{needle1}` + `{needle2}`, got {errors:?}"
                );
            }
        }
    }
}
