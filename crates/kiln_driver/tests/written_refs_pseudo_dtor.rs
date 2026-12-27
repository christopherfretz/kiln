//! The written qualifiers of pseudo-destructor-names (spec/ast.md
//! §18.11.1, WP-5579) through a module image: what an importer reads
//! is what it reads from the text. The PCH half is
//! `src/snap_tests/pseudo_dtor_links.rs` (this entry refuses one).

#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use kiln_ast::expr::ExprKind;
use kiln_ast::written_refs::{QualLink, RefQualifier, WrittenRefId};
use kiln_ast::{Ast, ExprId, RawId as _};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::{Loc, SourceManager, Span};
use scratch::scratch;

/// Forms a declaration image carries.
const CARRIED: &str = include_str!("fixtures/pseudo_dtor_forms.hpp");

/// More forms a declaration image refuses: `~D` found in the qualifier's class
/// at instantiation, a dependent component, one in a type's expression.
const REFUSED: [&str; 4] = [
    "template <class U> struct C { ~C() {} typedef C D; };
template <class T, class P> void r(P *p) { p->C<T>::~D(); }
",
    "template <class T, class P> void r(P &p) { p.T::~Q(); }
",
    "struct H { struct Inner { ~Inner() {} }; };
template <class T> void r(typename T::Inner *p) { p->T::Inner::~Inner(); }
",
    "struct B { ~B() {} };
template <class T> auto r(T *p) -> decltype(p->B::~B()) {}
",
];

/// A module's exported text (after `//OUT`, not exported) and an
/// importer's. `$D` is a dependent pseudo-destructor, `$N` one that is not.
type Form = (&'static str, &'static str);

const PRELUDE: &str = "struct B { ~B() {} };\ntypedef int I;\ntemplate <class T> T *mk();\n\
    template <bool> struct Q {};\ntemplate <class T> concept K = true;\n";
const DEPENDENT: &str = "mk<T>()->I::~I()";
const NOT_DEPENDENT: &str = "mk<int>()->I::~I()";

/// Forms that hold the expression in a type or a template argument: an
/// image with written references off, the replayed text with them on.
const REPLAYED: &[Form] = &[
    // Alias declarations and alias templates.
    ("using A = decltype($N);", "A *a;"),
    ("using A = decltype($N);", ""),
    ("template <class T> using A = decltype($D);", "A<int> *a;"),
    ("template <class T> using A = decltype($N);", "A<int> *a;"),
    // Parameter and return types.
    ("template <class T> void f(T, decltype($D) *) {}", "void u() { f(1, nullptr); }"),
    ("inline void f(decltype($N) *) {}", "void u() { f(nullptr); }"),
    ("void f(decltype($N) *);", "void u() { f(nullptr); }"),
    ("template <class T> auto f(T) -> decltype($D) {}", "void u() { f(1); }"),
    ("inline auto f() -> decltype($N) {}", "void u() { f(); }"),
    // Default template arguments, and the type of a non-type parameter.
    ("template <class T, class U = decltype($D)> struct S { U *u; };", "S<int> s;"),
    ("template <class T, class U = decltype($N)> struct S { U *u; };", "S<int> s;"),
    ("template <class T, bool V = noexcept($D)> struct S { Q<V> q; };", "S<int> s;"),
    ("template <class T, bool V = noexcept($N)> struct S { Q<V> q; };", "S<int> s;"),
    ("template <class T, bool V = noexcept($D)> void g(T) {}", "void u() { g(1); }"),
    ("template <class T, decltype($D) *V = nullptr> struct S {};", "S<int> s;"),
    ("template <template <class T, bool = noexcept($D)> class X> struct S {};", ""),
    ("template <class T, class U = int[noexcept($N) + 1]> struct S {};", "S<int> s;"),
    // Exception specifications.
    (
        "template <class T> void g(T) noexcept(noexcept($D)) {}",
        "void u() noexcept(noexcept(g(1))) { g(1); }",
    ),
    ("inline void g() noexcept(noexcept($N)) {}", "void u() { g(); }"),
    (
        "template <class T> struct S { void g() noexcept(noexcept($D)) {} };",
        "void u() { S<int>().g(); }",
    ),
    ("template <class T> struct S { ~S() noexcept(noexcept($D)) {} };", "void u() { S<int> s; }"),
    // Constraints that name a declaration the image has no word for.
    ("template <class T> requires (noexcept($N)) void g(T) {}", "void u() { g(1); }"),
    ("template <class T> concept C = noexcept($N);", "static_assert(C<int>);"),
    (
        "template <class T> concept C = requires (T *p) { p->I::~I(); { p->I::~I() } noexcept; requires noexcept(p->I::~I()); };",
        "static_assert(C<int>);",
    ),
    (
        "template <class T> concept C = requires { typename Q<noexcept($D)>; };",
        "static_assert(C<int>);",
    ),
    (
        "template <class T, bool V> concept C = V;\ntemplate <C<noexcept($N)> T> void g(T) {}\nvoid h(C<noexcept($N)> auto) {}",
        "void u() { g(1); h(1); }",
    ),
    (
        "template <class T> constexpr bool v = requires (T *p) { p->I::~I(); };",
        "static_assert(v<int>);",
    ),
    (
        "template <class T> bool g() { return requires (T *p) { p->I::~I(); }; }",
        "bool u() { return g<int>(); }",
    ),
    // Variables and variable templates.
    ("inline decltype($N) *v = nullptr;", "void *u() { return v; }"),
    ("extern decltype($N) *v;", "void *u() { return v; }"),
    ("template <class T> decltype($D) *v = nullptr;", "void *u() { return v<int>; }"),
    ("template <class T> decltype($N) *v = nullptr;", "void *u() { return v<int>; }"),
    (
        "template <class T, bool V> constexpr int v = V;\ntemplate <class T> struct S { int a[v<T, noexcept($D)> + 1]; };",
        "S<int> s;",
    ),
    // Member types, functions and data members.
    ("template <class T> struct S { typedef decltype($D) A; };", "S<int>::A *a;"),
    ("struct S { using A = decltype($N); };", "S::A *a;"),
    ("template <class T> struct S { decltype($D) g() {} };", "void u() { S<int>().g(); }"),
    ("struct S { decltype($N) g() {} };", "void u() { S().g(); }"),
    ("template <class T> struct S { decltype($D) *x; };", "S<int> s;"),
    ("struct S { decltype($N) *x; };", "S s;"),
    (
        "template <class T> struct S { static inline decltype($D) *x = nullptr; };",
        "void *u() { return S<int>::x; }",
    ),
    (
        "template <class T> struct S { static constexpr bool v = noexcept($D); static const int w = noexcept($D) + 1; };",
        "bool u() { return S<int>::v + S<int>::w; }",
    ),
    (
        "template <class T> struct S { static inline bool v = noexcept($D); };",
        "bool u() { return S<int>::v; }",
    ),
    (
        "template <class T> struct S { static int v; };\n//OUT\ntemplate <class T> int S<T>::v = ($D, 1);",
        "int u() { return S<int>::v; }",
    ),
    (
        "struct S { virtual void g(int *p) { p->I::~I(); } virtual decltype($N) h(); };",
        "void u(S &s) { s.h(); }",
    ),
    ("struct S { operator decltype($N) *() { return nullptr; } };", "void *u() { return S(); }"),
    // Base clauses.
    ("template <class T> struct S : Q<noexcept($D)> {};", "S<int> s;"),
    ("struct S : Q<noexcept($N)> {};", "S s;"),
    // Static assertions outside a function.
    ("static_assert(noexcept($N));", ""),
    ("struct S { static_assert(noexcept($N)); };", "S s;"),
    // Array bounds.
    ("template <class T> struct S { int a[noexcept($D) + 1]; };", "S<int> s;"),
    (
        "template <class T> void g(int (&)[noexcept($D) + 1], T) {}",
        "void u() { int a[2]; g(a, 1); }",
    ),
    ("using A = int[noexcept($N) + 1];", "A a;"),
    ("struct S { int a[noexcept($N) + 1]; };", "S s;"),
    ("extern int a[noexcept($N) + 1];", "int u() { return a[0]; }"),
    ("inline void g(int (&)[noexcept($N) + 1]) {}", "void u() { int a[2]; g(a); }"),
    ("inline int g() { static int a[noexcept($N) + 1]; return a[0]; }", "void u() { g(); }"),
    ("inline unsigned long g() { return sizeof(int[noexcept($N) + 1]); }", "void u() { g(); }"),
    ("inline unsigned long g() { return alignof(int[noexcept($N) + 1]); }", "void u() { g(); }"),
    (
        "inline void g(int *p) { int a[noexcept($N) + 1]; for (int i : a) p->I::~I(); }",
        "void u(int *p) { g(p); }",
    ),
    ("template <class T> void g() { int a[noexcept($D) + 1]; }", "void u() { g<int>(); }"),
    ("inline void g() { int a[noexcept($N) + 1]; }", "void u() { g(); }"),
    (
        "template <class T> struct S { int x; };\ninline S<int[noexcept($N) + 1]> *g() { return nullptr; }",
        "void u() { g(); }",
    ),
    ("using A = int[(noexcept($N), sizeof([] { return 1; })) + 1];", "A a;"),
    // Friends.
    ("template <class T> struct S { friend decltype($D) g(S) {} };", "void u(S<int> s) { g(s); }"),
    ("struct S { friend decltype($N) g(S) {} };", "void u(S s) { g(s); }"),
    (
        "template <class T> struct S { friend struct R; template <class U> friend decltype(mk<U>()->I::~I()) g(S, U); };",
        "S<int> s;",
    ),
    // Lambdas with it in their own type.
    ("inline auto l = [](int *p) -> decltype(p->I::~I()) {};", "void u(int *p) { l(p); }"),
    (
        "template <class T> void g(T *p) { [](auto *q) -> decltype(q->I::~I()) {}(p); }",
        "void u(int *p) { g(p); }",
    ),
    // Declarations and names in a body.
    ("template <class T> void g() { decltype($D) *x = nullptr; }", "void u() { g<int>(); }"),
    ("inline void g() { decltype($N) *x = nullptr; }", "void u() { g(); }"),
    ("template <class T> void g() { decltype($N) *x = nullptr; }", "void u() { g<int>(); }"),
    ("template <class T> void g() { typedef decltype($D) A; A *x; }", "void u() { g<int>(); }"),
    ("inline void g() { using A = decltype($N); A *x; }", "void u() { g(); }"),
    ("inline void g() { using A = decltype($N); }", "void u() { g(); }"),
    ("template <class T> void g() { Q<noexcept($D)> q; }", "void u() { g<int>(); }"),
    ("inline void g() { Q<noexcept($N)> q; }", "void u() { g(); }"),
    (
        "inline void g() { struct L { decltype($N) *x; void h(int *p) { p->I::~I(); } }; L l; }",
        "void u() { g(); }",
    ),
    (
        "template <class T> void g() { struct L { decltype($D) *x; void h(T *p) { p->I::~I(); } }; L().h(nullptr); }",
        "void u() { g<int>(); }",
    ),
    ("inline void *g(int *i) { return (decltype($N) *)i; }", "void u() { g(nullptr); }"),
    (
        "template <class T> void *g(T *i) { return static_cast<decltype($D) *>(i); }",
        "void u(int *i) { g(i); }",
    ),
    (
        "template <class T> unsigned long g() { return sizeof(Q<noexcept($D)>) + sizeof(decltype($D) *); }",
        "void u() { g<int>(); }",
    ),
    ("inline bool g() { return __is_same(decltype($N), void); }", "void u() { g(); }"),
    ("template <class V> void h() {}\ninline void g() { h<decltype($N)>(); }", "void u() { g(); }"),
    (
        "template <bool V> struct R { static void h() {} };\ninline void g() { R<noexcept($N)>::h(); }",
        "void u() { g(); }",
    ),
    (
        "template <class T, bool V> struct R { static void h() {} };\ntemplate <class T> void g() { R<T, noexcept($D)>::h(); }",
        "void u() { g<int>(); }",
    ),
    ("void g(int *p) { decltype(p->I::~I()) *x; }", "void u(int *p) { g(p); }"),
    // Partial and explicit specializations.
    (
        "template <class T, bool V> struct S {};\ntemplate <class T> struct S<T *, noexcept($N)> { int x; };",
        "S<int *, true> s;",
    ),
    (
        "template <class T, bool V> struct S {};\ntemplate <class T> struct S<T *, noexcept($D)> { int x; };",
        "S<int *, true> s;",
    ),
    (
        "template <class T, class V> struct S {};\ntemplate <class T> struct S<T, decltype($D)> { int x; };",
        "S<int, void> s;",
    ),
    (
        "template <class T, class V> constexpr int v = 0;\ntemplate <class T> constexpr int v<T, decltype($D)> = 1;",
        "int u() { return v<int, void>; }",
    ),
    (
        "template <bool V> struct S {};\ntemplate <> struct S<noexcept($N)> { int x; };",
        "S<true> s;",
    ),
    (
        "template <class V> void g() {}\ntemplate <> inline void g<decltype($N)>() {}",
        "void u() { g<void>(); }",
    ),
    (
        "template <class T, bool V> struct S { int x; };\ntemplate <> struct S<int, noexcept($N)> { int y; };",
        "S<int, true> t;",
    ),
    (
        "template <class T> struct S { int x; };\ntemplate <> struct S<int[noexcept($N) + 1]> { int y; };",
        "S<int[2]> t;",
    ),
    (
        "template <class T, bool V> struct S { int x; };\nstruct H { S<int, noexcept($N)> s; };",
        "H h; S<int, true> t;",
    ),
    // An explicit instantiation declaration, a deduction guide.
    (
        "template <class T> void g(T *p) { p->I::~I(); }\nextern template void g<int>(int *);",
        "void u(int *p) { g(p); }",
    ),
    (
        "template <class T> struct S { S(T) {} };\ntemplate <class T> S(T *, decltype($D) *) -> S<T *>;",
        "S s(1);",
    ),
    ("template <class T> struct S { S(T) {} };\nS(int *) -> S<int[noexcept($N) + 1]>;", "S s(1);"),
    // Something else refused first: a parameter's name.
    (
        "inline void g(int *p, int (&a)[noexcept(p->I::~I()) + 1]) {}",
        "void u(int (&a)[2]) { g(nullptr, a); }",
    ),
    // One macro's tokens: an argument used twice, two uses in its body, one
    // in a parameter of a function whose body the image leaves out.
    (
        "#define M(x) using A = int[K<int> + x]; inline bool f() { return x; }\nM(noexcept($N))",
        "A a; bool u() { return f(); }",
    ),
    (
        "#define M(x) inline bool f() { return x; } using A = int[K<int> + x];\nM(noexcept($N))",
        "A a; bool u() { return f(); }",
    ),
    (
        "#define X noexcept($N)\n#define M using A = int[K<int> + X]; inline bool f() { return X; }\nM",
        "A a; bool u() { return f(); }",
    ),
    (
        "#define M(x) void g(int *p, int (&a)[K<int> + x]) { (void)x; }\nM(noexcept($N))",
        "void u(int (&a)[2]) { g(nullptr, a); }",
    ),
    // Declarators that share a specifier.
    (
        "inline int (*a)[K<int> + noexcept($N)] = nullptr, *b = nullptr;",
        "bool u() { return a || b; }",
    ),
    ("inline decltype($N) *a = nullptr, *b = nullptr;", "bool u() { return a || b; }"),
    // Beside bodies the image leaves out, and in the declaration of one. A
    // local class of such a body has no declaration to name.
    (
        "void g(int *p) { struct L { void h(int *p) { p->I::~I(); } }; p->I::~I(); }",
        "void u(int *p) { g(p); }",
    ),
    (
        "void g(int *p) { p->I::~I(); }\nusing A = int[K<int> + noexcept($N)];\nvoid h(int *p) { p->I::~I(); }",
        "A a;",
    ),
    (
        "struct S { int a; S(int (&x)[K<int> + noexcept($N)]) : a(1) {} };",
        "void u(int (&a)[2]) { S s(a); }",
    ),
    (
        "struct S { void g(int (&a)[2]); };\n//OUT\nvoid S::g(int (&a)[K<int> + noexcept($N)]) {}",
        "void u(int (&a)[2]) { S().g(a); }",
    ),
    ("struct S { void g(int (&a)[K<int> + noexcept($N)]) = delete; };", "S s;"),
    ("struct S { S() noexcept(noexcept($N)) = default; };", "S s;"),
    // Beside one the image could carry.
    (
        "inline void g(int *p) { p->I::~I(); }\nusing A = int[noexcept($N) + 1];",
        "void u(int *p) { g(p); }",
    ),
];

/// Forms with something an image's type or argument cannot have (`$B`)
/// ahead of the pseudo-destructor, in their operand `$E` or in an argument
/// before it. The image could go on without the whole written form.
const BEHIND: &[Form] = &[
    ("using A = int[$E];", "A a;"),
    ("typedef int A[$E];", "A a;"),
    ("struct S { int a[$E]; };", "S s;"),
    ("struct S { static int a[$E]; };", "int u() { return S::a[0]; }"),
    ("struct S { static inline int a[$E]; };", "int u() { return S::a[0]; }"),
    ("extern int a[$E];", "int u() { return a[0]; }"),
    ("inline int a[$E];", "int u() { return a[0]; }"),
    ("int a[$E];", "int u() { return a[0]; }"),
    ("inline int g() { int a[$E] = {}; return a[0]; }", "int u() { return g(); }"),
    ("inline int g() { static int a[$E]; return a[0]; }", "int u() { return g(); }"),
    ("inline void g(int (&a)[$E]) {}", "void u() { using G = decltype(g); }"),
    ("void g(int (&a)[$E]) {}", "void u() { using G = decltype(g); }"),
    ("void g(int (*a)[$E]);", "void u() { g(nullptr); }"),
    ("inline int (*g())[$E] { return nullptr; }", "void u() { g(); }"),
    ("inline void *g(void *p) { return (int (*)[$E])p; }", "void u() { g(nullptr); }"),
    ("inline int g() { return sizeof(int[$E]); }", "void u() { g(); }"),
    ("inline void *g() { return new int[2][$E]; }", "void u() { g(); }"),
    ("inline void *v = (__typeof__(int[$E]) *)nullptr;", "void *u() { return v; }"),
    ("inline auto l = [] { int a[$E] = {}; return a[0]; };", "int u() { return l(); }"),
    ("struct S {};\ninline int (S::*v)[$E] = nullptr;", "bool u() { return v == nullptr; }"),
    ("struct S { friend void g(int (*)[$E]) {} };", "S s;"),
    (
        "template <bool V> struct S { int x; };\ntemplate <> struct S<($E != 0)> { int y; };",
        "S<true> s;",
    ),
    (
        "template <bool V> int g() { return 1; }\ntemplate <> inline int g<($E != 0)>() { return 2; }",
        "int u() { return g<true>(); }",
    ),
    (
        "template <bool V> constexpr int v = 1;\ntemplate <> constexpr int v<($E != 0)> = 2;",
        "int u() { return v<true>; }",
    ),
    (
        "template <bool U, bool V> struct S { int x; };\ntemplate <> struct S<($B != 0), noexcept($N)> { int y; };",
        "S<true, true> s;",
    ),
    (
        "template <bool U, bool V> struct S { int x; };\ntemplate <> struct S<noexcept($N), ($B != 0)> { int y; };",
        "S<true, true> s;",
    ),
    (
        "template <bool U, bool V> int g() { return 1; }\ntemplate <> inline int g<($B != 0), noexcept($N)>() { return 2; }",
        "int u() { return g<true, true>(); }",
    ),
    (
        "template <bool U, bool V> constexpr int v = 1;\ntemplate <> constexpr int v<($B != 0), noexcept($N)> = 2;",
        "int u() { return v<true, true>; }",
    ),
    // A constructor with initializers that are not written (WP-5579).
    ("struct X { X() {} };\nstruct S : X { S(int (&x)[$E]) {} };", CTOR),
    ("struct X { X() {} };\nstruct S { X m; S(int (&x)[$E]) {} };", CTOR),
    ("struct S { int m = 3; S(int (&x)[$E]) {} };", CTOR),
    ("struct X { X() {} };\nstruct S : X { S(int (&x)[$E]); };\n//OUT\nS::S(int (&x)[2]) {}", CTOR),
    ("struct X { X() {} };\nstruct S : X { S(int (&x)[2]); };\n//OUT\nS::S(int (&x)[$E]) {}", CTOR),
];

/// The importer of a class `S` made from an array.
const CTOR: &str = "void u(int (&a)[2]) { S s(a); }";

/// What stands for `$B`.
const REFUSED_FIRST: [(&str, &str); 3] = [
    ("concept", "K<int>"),
    ("lambda", "sizeof([] { return 1; })"),
    ("requires", "requires { mk<int>(); }"),
];

/// Forms an image carries among its bodies, with the link.
const IN_BODIES: &[Form] = &[
    // Default arguments and default member initializers.
    ("template <class T> void g(T, bool = noexcept($D)) {}", "void u() { g(1); }"),
    ("inline void g(bool = noexcept($N)) {}", "void u() { g(); }"),
    (
        "template <class T> struct S { void g(bool = noexcept($D)) {} };",
        "void u() { S<int>().g(); }",
    ),
    ("template <class T> struct S { bool b = noexcept($D); };", "S<int> s;"),
    ("struct S { bool b = noexcept($N); };", "S s;"),
    // `explicit`, requires-clauses, concepts.
    ("struct S { template <class T> explicit(noexcept($D)) S(T) {} };", "S s(1);"),
    ("struct S { explicit(noexcept($N)) S(int) {} };", "S s(1);"),
    ("template <class T> struct S { explicit(noexcept($D)) S(T) {} };", "S<int> s(1);"),
    ("template <class T> requires (noexcept($D)) void g(T) {}", "void u() { g(1); }"),
    ("template <class T> requires (noexcept($D)) struct S {};", "S<int> s;"),
    ("template <class T> void g(T) requires (noexcept($D)) {}", "void u() { g(1); }"),
    (
        "template <class T> struct S { void g() requires (noexcept($D)) {} };",
        "void u() { S<int>().g(); }",
    ),
    ("template <class T> concept C = noexcept($D);", "static_assert(C<int>);"),
    ("template <class T> concept C = requires { $D; };", "static_assert(C<int>);"),
    // Static assertions, initializers.
    ("template <class T> struct S { static_assert(noexcept($D)); };", "S<int> s;"),
    ("template <class T> void g() { static_assert(noexcept($D)); }", "void u() { g<int>(); }"),
    ("inline void g() { static_assert(noexcept($N)); }", "void u() { g(); }"),
    ("inline bool v = noexcept($N);", "bool u() { return v; }"),
    ("inline constexpr bool v = noexcept($N);", "bool u() { return v; }"),
    ("template <class T> constexpr bool v = noexcept($D);", "bool u() { return v<int>; }"),
    ("struct S { static int a; };\n//OUT\nint S::a = ($N, 1);", "int u() { return S::a; }"),
    // Widths, alignments, enumerators.
    ("template <class T> struct S { int x : noexcept($D) + 1; };", "S<int> s;"),
    ("struct S { int x : noexcept($N) + 1; };", "S s;"),
    ("struct alignas(noexcept($N) ? 8 : 4) S { int x; };", "S s;"),
    ("template <class T> struct alignas(noexcept($D) ? 8 : 4) S { int x; };", "S<int> s;"),
    (
        "template <class T> struct S { enum E { e = noexcept($D) }; };",
        "int u() { return S<int>::e; }",
    ),
    // In a body: a bound, a case, template arguments, a branch not taken.
    ("template <class T> int *g() { return new int[noexcept($D) + 1]; }", "void u() { g<int>(); }"),
    ("inline int *g() { return new int[noexcept($N) + 1]; }", "void u() { g(); }"),
    ("inline void g(int i) { switch (i) { case noexcept($N): break; } }", "void u() { g(1); }"),
    (
        "template <bool V> void h() {}\ntemplate <class T> void g() { h<noexcept($D)>(); }",
        "void u() { g<int>(); }",
    ),
    ("template <bool V> void h() {}\ninline void g() { h<noexcept($N)>(); }", "void u() { g(); }"),
    (
        "template <bool V> constexpr bool v = V;\ninline bool g() { return v<noexcept($N)>; }",
        "void u() { g(); }",
    ),
    ("inline void g(int *p) { if constexpr (false) p->I::~I(); }", "void u(int *p) { g(p); }"),
    // A lambda, a specialization, an instantiation the module made.
    ("inline auto l = [](int *p) { p->I::~I(); };", "void u(int *p) { l(p); }"),
    (
        "template <class T> void g(T *) {}\ntemplate <> inline void g<int>(int *p) { p->I::~I(); }",
        "void u(int *p) { g(p); }",
    ),
    (
        "template <class T> constexpr int g(T *p) { if (p) p->I::~I(); return 1; }\ninline constexpr int k = g<int>(nullptr);",
        "int u() { return k; }",
    ),
];

/// Forms with no image, with or without written references.
const NO_IMAGE: &[Form] = &[
    // A lambda in a type.
    ("template <class T> using L = decltype([](T *p) { p->I::~I(); });", "L<int> *l;"),
    ("using L = decltype([](int *p) { p->I::~I(); });", "L *l;"),
    (
        "template <class T> void g() { decltype([](T *p) { p->I::~I(); }) l; }",
        "void u() { g<int>(); }",
    ),
    // An explicit instantiation definition.
    ("template <bool V> struct S { int x; };\ntemplate struct S<noexcept($N)>;", "S<true> s;"),
    (
        "template <class T> struct S { void g(T *p) { p->I::~I(); } };\ntemplate struct S<int>;",
        "void u(int *p) { S<int>().g(p); }",
    ),
    (
        "template <class T> void g(T *p) { p->I::~I(); }\ntemplate void g<int>(int *);",
        "void u(int *p) { g(p); }",
    ),
    (
        "template <class T> auto g(T *p) -> decltype(p->I::~I()) {}\ntemplate void g<int>(int *);",
        "void u(int *p) { g(p); }",
    ),
    (
        "template <class T> bool v = noexcept($D);\ntemplate bool v<int>;",
        "bool u() { return v<int>; }",
    ),
    ("template <class T> struct S { decltype($D) *x; };\ntemplate struct S<int>;", "S<int> s;"),
    // A default a specialization declared in the module took.
    (
        "template <class T, bool V = noexcept($D)> struct S { int a; };\ntemplate <> struct S<int> { int b; };",
        "int u(S<int> s) { return s.b; }",
    ),
    (
        "template <class T, bool V = noexcept($N)> struct S { int a; };\ntemplate <> struct S<int> { int b; };",
        "int u(S<int> s) { return s.b; }",
    ),
    // A type from a body, or of an initializer.
    (
        "struct T2 { int (*a)[2]; int b; };\nauto [p, q] = T2{(int (*)[noexcept($N) + 1])nullptr, 1};",
        "void *u() { return p; }",
    ),
    (
        "int (*arr[1])[2];\nauto [p] = (int (*(&)[1])[noexcept($N) + 1])arr;",
        "void *u() { return p; }",
    ),
    (
        "struct S { operator auto() { return (int (*)[noexcept($N) + 1])nullptr; } };",
        "void u() { int (*p)[2] = S(); }",
    ),
    (
        "auto g() { struct L { int a[noexcept($N) + 1]; }; return L{}; }",
        "int u() { return g().a[0]; }",
    ),
    (
        "auto g() { return [] { int a[noexcept($N) + 1] = {}; return a[0]; }; }",
        "int u() { return g()(); }",
    ),
    ("auto g() { return [](int (*)[noexcept($N) + 1]) {}; }", "void u() { g()(nullptr); }"),
    (
        "auto g() try { return (int (*)[noexcept($N) + 1])nullptr; } catch (...) { throw; }",
        "void *u() { return g(); }",
    ),
];

/// Forms whose expression is in a type or argument written in a body the
/// image leaves out, or in an initializer. An importer could have the type
/// without the expression: by a deduced type, or by a specialization that
/// keeps the arguments it was first named with.
const FROM_A_BODY: &[Form] = &[
    // A deduced return type, in each spelling.
    ("auto g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("auto g() { return (int (*)[$E])nullptr; }", "inline auto v = g();\nvoid *u() { return v; }"),
    ("auto g() { return (int (*)[$E])nullptr; }", "using G = decltype(g());\nG v;"),
    ("auto g() { return (int (*)[$E])nullptr; }", "inline auto f = &g;\nvoid *u() { return f(); }"),
    ("auto g() -> auto { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("auto *g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("auto &g() { static int a[$E]; return a; }", "int u() { return g()[0]; }"),
    ("int a[2];\nauto &g() { return (int (&)[$E])a; }", "int u() { return g()[0]; }"),
    ("decltype(auto) g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("K auto g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("K auto *g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("K decltype(auto) g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("template <class T> struct X {};\nauto g() { return X<int[$E]>{}; }", "void u() { g(); }"),
    ("inline auto g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    ("constexpr auto g() { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    // The same of members, friends, specializations, redeclarations.
    ("struct S { auto g() { return (int (*)[$E])nullptr; } };", "void *u() { return S().g(); }"),
    ("struct S { auto g(); };\n//OUT\nauto S::g() { return (int (*)[$E])nullptr; }", "int k;"),
    (
        "struct S { static auto g() { return (int (*)[$E])nullptr; } };",
        "void *u() { return S::g(); }",
    ),
    (
        "struct S { friend auto g(S) { return (int (*)[$E])nullptr; } };",
        "void *u() { return g(S()); }",
    ),
    (
        "template <class T> auto g() { return 1; }\ntemplate <> auto g<int>() { return (int (*)[$E])nullptr; }",
        "void *u() { return g<int>(); }",
    ),
    (
        "template <class T> struct S { int g() { return 1; } };\ntemplate <> struct S<int> { auto g() { return (int (*)[$E])nullptr; } };",
        "void *u() { return S<int>().g(); }",
    ),
    (
        "auto g();\nauto g() { return (int (*)[$E])nullptr; }\nauto g();",
        "void *u() { return g(); }",
    ),
    (
        "inline void f() {}\n//OUT\nauto h() { return (int (*)[$E])nullptr; }\nexport inline void *g() { return h(); }",
        "void *u() { return g(); }",
    ),
    // What takes its type from such a function.
    (
        "auto g() { return (int (*)[$E])nullptr; }\nauto h() { return g(); }",
        "void *u() { return h(); }",
    ),
    ("auto g() { return (int (*)[$E])nullptr; }\nauto v = g();", "void *u() { return v; }"),
    (
        "auto g() { return (int (*)[$E])nullptr; }\nstruct S { static inline auto v = g(); };",
        "void *u() { return S::v; }",
    ),
    (
        "template <class T> struct X { T *p; };\nauto g() { return (int (*)[$E])nullptr; }\nusing Z = X<decltype(g())>;",
        "Z z;",
    ),
    (
        "template <class T> struct Y { Y(T) {} };\nauto g() { return Y((int (*)[$E])nullptr); }",
        "void u() { g(); }",
    ),
    // A specialization first named in a body the image leaves out.
    (
        "template <class T> T *f() { return nullptr; }\nvoid g() { f<int[$E]>(); }\ninline void *h() { return f<int[2]>(); }",
        "void *u() { return h(); }",
    ),
    (
        "template <class T> T f(T t) { return t; }\nvoid g() { f((int (*)[$E])nullptr); }\ninline void *h(int (*p)[2]) { return f(p); }",
        "void *u() { return h(nullptr); }",
    ),
    (
        "template <class T> constexpr T *w = nullptr;\nvoid *g() { return w<int[$E]>; }\ninline void *h() { return w<int[2]>; }",
        "void *u() { return h(); }",
    ),
    (
        "template <int N> constexpr int w = N;\nint g() { return w<$E>; }\ninline int h() { return w<2>; }",
        "int u() { return h(); }",
    ),
    (
        "template <class T> struct W { static inline T *s = nullptr; };\nvoid *g() { return W<int[$E]>::s; }\ninline void *h() { return W<int[2]>::s; }",
        "void *u() { return h(); }",
    ),
    (
        "template <class T> int f() { return sizeof(T); }\nint g() { struct L { int a[$E]; }; return f<L>(); }",
        "int u() { return f<int>(); }",
    ),
    (
        "template <class T> int f(T t) { return t(); }\nint g() { return f([] { int a[$E] = {}; return a[0]; }); }",
        "int u() { return f([] { return 1; }); }",
    ),
    (
        "template <class T> struct X { T *p; };\nvoid g() { X<int[$E]> x; }\ninline X<int[2]> v;",
        "void *u() { return v.p; }",
    ),
    // A block-scope redeclaration there, and a type no declaration takes.
    (
        "extern int a[];\nvoid g() { extern int a[$E]; a[0] = 1; }\nextern int a[];",
        "int u() { return a[0]; }",
    ),
    (
        "void g() { void f(int (*)[$E]); f(nullptr); }\nvoid f(int (*)[2]);",
        "void u() { f(nullptr); }",
    ),
    ("int (*g())[2] { return (int (*)[$E])nullptr; }", "void *u() { return g(); }"),
    // The type of a variable, a closure or a member, taken from its initializer.
    ("auto v = (int (*)[$E])nullptr;", "void *u() { return v; }"),
    ("int a[2];\nauto &v = (int (&)[$E])a;", "int u() { return v[0]; }"),
    ("decltype(auto) v = (int (*)[$E])nullptr;", "void *u() { return v; }"),
    ("K auto v = (int (*)[$E])nullptr;", "void *u() { return v; }"),
    ("struct S { static inline auto v = (int (*)[$E])nullptr; };", "void *u() { return S::v; }"),
    (
        "template <class T> struct Y { T t; Y(T t) : t(t) {} };\nY v((int (*)[$E])nullptr);",
        "void *u() { return v.t; }",
    ),
    ("auto l = [] { return (int (*)[$E])nullptr; };", "void *u() { return l(); }"),
    (
        "auto l = [] { return (int (*)[$E])nullptr; };\ninline decltype(l()) v = nullptr;",
        "void *u() { return v; }",
    ),
    ("auto l = []() -> int (*)[$E] { return nullptr; };", "void *u() { return l(); }"),
    ("auto l = [](auto x) { return (int (*)[$E])nullptr; };", "void *u() { return l(1); }"),
    ("template <class T> auto g(T) { return (int (*)[$E])nullptr; }", "void *u() { return g(1); }"),
    (
        "struct M { int a[$E]; };\nstruct S { M m; S() = default; S(const S &) = default; };",
        "void u(S &s) { S t(s); }",
    ),
];

/// Forms whose expression is of a body the image leaves out: that of a
/// function that is not inline, with a constructor's initializers.
const LEFT_OUT: &[Form] = &[
    ("void g(int *p) { p->I::~I(); }", "void u(int *p) { g(p); }"),
    (
        "struct S { void g(int *p); };\n//OUT\nvoid S::g(int *p) { p->I::~I(); }",
        "void u(int *p) { S().g(p); }",
    ),
    (
        "struct S { int a; S(int *p); };\n//OUT\nS::S(int *p) : a((p->I::~I(), 1)) {}",
        "void u(int *p) { S s(p); }",
    ),
    ("struct S { int a; S(int *p) : a((p->I::~I(), 1)) {} };", "void u(int *p) { S s(p); }"),
    ("struct S { int *p; ~S() { p->I::~I(); } };", "void u() { S s; }"),
    (
        "struct S { void g(int *p) { p->I::~I(); } };\ninline auto m = &S::g;",
        "void u(int *p) { (S().*m)(p); }",
    ),
    (
        "inline void h() {}\n//OUT\nstatic void g(int *p) { p->I::~I(); }\nvoid k(int *p) { g(p); }",
        "void u() { h(); }",
    ),
    (
        "struct S { int a, b; S(int *p) : b(noexcept($N)), a((p->I::~I(), 1)) {} };",
        "void u(int *p) { S s(p); }",
    ),
    (
        "struct X { X(int) {} };\nstruct S : X { S(int *p) : X((p->I::~I(), 1)) { p->I::~I(); } };",
        "void u(int *p) { S s(p); }",
    ),
    ("struct S { friend void g(S, int *p) { p->I::~I(); } };", "void u(S s, int *p) { g(s, p); }"),
    (
        "template <class T> void g(T *) {}\ntemplate <> void g<int>(int *p) { p->I::~I(); }",
        "void u(int *p) { g(p); }",
    ),
    ("#define M void g(int *p) { p->I::~I(); }\nM", "void u(int *p) { g(p); }"),
    ("#define M(x) void g(int *p) { x; }\nM(p->I::~I())", "void u(int *p) { g(p); }"),
];

const USES: &str = "\
void uses(B *b, N::Q *q, N::X<int> *x, int *i) {
  f1(b); f2(b); f2(i); f3(q); f4(q); f5(b); f6(b); f7(*b); D1<int>().f(); D2<B>().f();
  f8<int>(x); f9(b); f11(i); f12(1); f13(1); M<int>().m(i); f14(b); f15(b); f16(i);
}
";

fn kiln(dir: &Path, args: &[&str]) -> String {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(o.status.success(), "kiln++ {args:?}:\n{stderr}");
    stderr
}

fn row(ast: &Ast, sm: &SourceManager, id: WrittenRefId) -> String {
    let r = ast.written_refs.get(id);
    let text = sm.span_text(Span::new(r.range.lo, r.range.hi)).expect("the entry's text");
    format!("{text}@{}<{}>", at(sm, r.range.lo), r.role.spelling())
}

fn at(sm: &SourceManager, loc: Loc) -> String {
    let lc = sm.line_col(loc).expect("a file location");
    format!("{}:{}", lc.line, lc.col)
}

fn components(ast: &Ast, sm: &SourceManager, mut q: RefQualifier) -> String {
    let mut out = String::new();
    loop {
        let one = match q.link() {
            QualLink::None => return out,
            QualLink::Global => return format!("::{out}"),
            QualLink::Specifier => return format!("(specifier)::{out}"),
            QualLink::Entry(id) => {
                q = ast.written_refs.get(id).qualifier;
                row(ast, sm, id)
            }
        };
        out = format!("{one}::{out}");
    }
}

/// A line per pseudo-destructor, in creation order.
fn links(args: &[&str], dir: &Path, main: &str) -> Vec<String> {
    let mut all = vec!["-std=c++20".to_owned(), "-fsyntax-only".to_owned()];
    all.extend(args.iter().map(|&a| a.to_owned()));
    all.push(dir.join(main).to_str().unwrap().to_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &all, opts, |fe| {
        let (ast, sm) = (fe.ast, fe.sm);
        let lines = (1..=u32::try_from(ast.exprs.len()).unwrap())
            .filter_map(ExprId::from_raw)
            .filter(|&e| ast.exprs.get(e).kind() == ExprKind::CXXPseudoDestructorExpr)
            .map(|e| {
                let object = ast.exprs.get(ast.exprs.pseudo_destructor(e).0).ty();
                let dep = if ast.types.is_dependent(object) { "dep " } else { "" };
                let link = ast.written_refs.pseudo_dtor_link(e).map(|l| {
                    let name = l.name.map_or("(no row)".to_owned(), |id| row(ast, sm, id));
                    format!("{}~{name}", components(ast, sm, l.qualifier))
                });
                format!("{} {dep}{link:?}", at(sm, ast.exprs.get(e).loc()))
            })
            .collect::<Vec<_>>();
        let any = lines.iter().any(|l| l.contains("Some("));
        assert_eq!(ast.written_refs.pseudo_dtor_mem_row().is_some(), any);
        lines
    })
    .unwrap();
    assert_eq!(report.errors, 0, "{:?}", report.first_error);
    report.value.unwrap()
}

fn linked(lines: &[String]) -> usize {
    lines.iter().filter(|l| l.contains("Some(")).count()
}

/// Sorted, each line once: an importer may instantiate again what the
/// module instantiated.
fn set(mut lines: Vec<String>) -> Vec<String> {
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// Precompiles `m.cppm` asking for a declaration image and imports it:
/// whether there is one, which the importer must then use.
fn image(dir: &Path, compat: &str, refs: &[&str]) -> bool {
    let flags = [&["-std=c++20", compat, "-fkiln-bmi-image", "-v"], refs].concat();
    let out = ["--precompile", "-x", "c++-module", "m.cppm", "-o", "m.pcm"];
    let made = kiln(dir, &[&flags[..], &out[..]].concat());
    let import =
        kiln(dir, &[&flags[..], &["-fsyntax-only", "-fmodule-file=m=m.pcm", "i.cpp"]].concat());
    let image = import.contains("imported 'm' from its declaration image");
    assert_eq!(image, made.contains("with a declaration image"), "{made}\n{import}");
    image
}

fn write(dir: &Path, src: &str, uses: &str) {
    fs::write(dir.join("m.cppm"), src).unwrap();
    fs::write(dir.join("i.cpp"), format!("import m;\n{uses}")).unwrap();
}

/// What an importer of `m.pcm` reads, from the image if there is one and
/// from the text.
fn both(dir: &Path, compat: &str) -> (Vec<String>, Vec<String>) {
    let file = format!("-fmodule-file=m={}", dir.join("m.pcm").to_str().unwrap());
    let from_image = set(links(&[compat, "-fkiln-bmi-image", &file], dir, "i.cpp"));
    (from_image, set(links(&[compat, &file], dir, "i.cpp")))
}

/// Precompiles `m.cppm` with a declaration image if one can carry it, and
/// compares what an importer reads with and without the image. Returns the
/// importer's lines and whether it used the image.
fn module(dir: &Path, compat: &str, src: &str, uses: &str) -> (Vec<String>, bool) {
    write(dir, src, uses);
    let image = image(dir, compat, &["-fkiln-written-refs"]);
    let (from_image, replayed) = both(dir, compat);
    assert_eq!(from_image, replayed, "{compat}: the image against the text of\n{src}");
    (from_image, image)
}

/// Whether a table's forms have an image with written references `on` and
/// `off`.
#[derive(Clone, Copy)]
struct Expect {
    on: bool,
    off: bool,
}

/// Checks `forms` at both levels, and reports every one that differs.
fn check(name: &str, forms: &[(&str, &str)], expect: Expect) {
    let dir = scratch(&format!("pseudo-dtor-{name}"));
    let mut wrong = String::new();
    for &(src, uses) in forms {
        let (exported, rest) = src.split_once("//OUT\n").unwrap_or((src, ""));
        let src = format!("export module m;\nexport {{\n{PRELUDE}{exported}\n}}\n{rest}\n")
            .replace("$D", DEPENDENT)
            .replace("$N", NOT_DEPENDENT);
        write(&dir, &src, uses);
        for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
            let mut bad = |what: String| writeln!(wrong, "{compat} {exported}{rest}: {what}");
            let off = image(&dir, compat, &[]);
            if off != expect.off {
                bad(format!("written references off, image: {off}")).unwrap();
            }
            let on = image(&dir, compat, &["-fkiln-written-refs"]);
            if on != expect.on {
                bad(format!("written references on, image: {on}")).unwrap();
            }
            let (from_image, text) = both(&dir, compat);
            // Every form is written with a qualifier: no expression may
            // be without its link, wherever it was read from.
            for lines in [&from_image, &text] {
                if linked(lines) != lines.len() {
                    bad(format!("an expression without its link: {lines:#?}")).unwrap();
                }
            }
            if text.is_empty() {
                bad("no pseudo-destructor".to_owned()).unwrap();
            }
            if from_image != text {
                bad(format!("the importer has {from_image:#?}, not {text:#?}")).unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "\n{wrong}");
}

#[test]
fn a_module_image_has_the_links_of_the_text() {
    let dir = scratch("pseudo-dtor-bmi");
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let src = format!("export module m;\nexport {{\n{CARRIED}}}\n");
        let (lines, image) = module(&dir, compat, &src, USES);
        assert!(image);
        assert_eq!((lines.len(), linked(&lines)), (26, 25), "{compat}: {lines:#?}");

        let uses = [
            "void u(C<int> *c) { r<int>(c); }\n",
            "struct Q { ~Q() {} }; void u(Q &q) { r<Q>(q); }\n",
            "void u(H::Inner *i) { r<H>(i); }\n",
            "void u(B *b) { r(b); }\n",
        ];
        for (src, uses) in REFUSED.iter().zip(uses) {
            let src = format!("export module m;\nexport {{\n{src}}}\n");
            let (lines, image) = module(&dir, compat, &src, uses);
            assert!(!image, "{src}");
            assert_eq!((lines.len(), linked(&lines)), (1, 1), "{lines:#?}");
        }
    }
}

/// A pseudo-destructor of a template in the global module fragment has
/// the rows of the preamble's text, which an importer records itself.
#[test]
fn a_link_into_the_preamble_is_the_text_s() {
    let dir = scratch("pseudo-dtor-gmf");
    let gmf = "typedef int I;\ntemplate <class T> void d(T *p) { p->I::~I(); }\n";
    fs::write(dir.join("g.h"), gmf).unwrap();
    let src = "module;\n#include \"g.h\"\nexport module m;\n\
               export inline void mine(int *p) { d(p); }\n\
               export template <class T> void tm(T *p) { d(p); p->T::~T(); }\n";
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let (lines, _) = module(&dir, compat, src, "void u(int *p) { mine(p); tm(p); }\n");
        assert_eq!((lines.len(), linked(&lines)), (4, 4), "{compat}: {lines:#?}");
    }
}

/// What the unit imports is its preamble's too: an importer replays the
/// import, and so has the links of the imported unit.
#[test]
fn an_imported_unit_s_links_are_the_preamble_s() {
    let dir = scratch("pseudo-dtor-import");
    let a = "export module a;\ntypedef int I;\nexport using A = int[noexcept(I().I::~I()) + 1];\n\
             export template <class T> void d(T *p) { p->I::~I(); }\n";
    fs::write(dir.join("a.cppm"), a).unwrap();
    let src = "export module m;\nimport a;\nexport inline void mine(int *p) { typedef int J; p->J::~J(); }\n";
    write(&dir, src, "import a;\nvoid u(int *p) { mine(p); d(p); }\n");
    let file = format!("-fmodule-file=a={}", dir.join("a.pcm").to_str().unwrap());
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let flags = ["-std=c++20", compat, "-fkiln-written-refs", "-fkiln-bmi-image", "-v"];
        kiln(&dir, &[&flags[..], &["--precompile", "a.cppm", "-o", "a.pcm"]].concat());
        let made =
            kiln(&dir, &[&flags[..], &[&file, "--precompile", "m.cppm", "-o", "m.pcm"]].concat());
        assert!(made.contains("wrote module file 'm.pcm'"), "{made}");
        assert!(made.contains("with a declaration image"), "{made}");
        let m = format!("-fmodule-file=m={}", dir.join("m.pcm").to_str().unwrap());
        let from_image = set(links(&[compat, "-fkiln-bmi-image", &file, &m], &dir, "i.cpp"));
        let replayed = set(links(&[compat, &file, &m], &dir, "i.cpp"));
        assert_eq!(from_image, replayed, "{compat}");
        assert_eq!((from_image.len(), linked(&from_image)), (4, 4), "{from_image:#?}");
    }
}

/// The standard library names no destructor with a qualifier: its
/// pseudo-destructors have no link, and the table is not allocated.
fn standard_headers(compat: &str) {
    const HEADERS: &str = "algorithm any array atomic bitset charconv chrono condition_variable \
        deque filesystem format forward_list fstream functional future iomanip iostream list map \
        memory memory_resource mutex numeric optional queue random ranges regex scoped_allocator \
        set shared_mutex span sstream stack string string_view thread tuple unordered_map \
        unordered_set variant vector";
    let dir = scratch(&format!("pseudo-dtor-headers{compat}"));
    let mut src = String::new();
    for h in HEADERS.split_whitespace() {
        writeln!(src, "#include <{h}>").unwrap();
    }
    fs::write(dir.join("all.cpp"), src).unwrap();
    let lines = links(&[compat], &dir, "all.cpp");
    assert!(!lines.is_empty(), "{compat}: the library has pseudo-destructors");
    assert_eq!(linked(&lines), 0, "{compat}: {lines:#?}");
}

#[test]
fn the_standard_headers_have_no_link_at_22() {
    standard_headers("-fclang-compat=22");
}

#[test]
fn the_standard_headers_have_no_link_at_19() {
    standard_headers("-fclang-compat=19");
}

#[test]
fn a_type_with_the_expression_is_replayed() {
    let (one, two) = REPLAYED.split_at(REPLAYED.len() / 2);
    let expect = Expect { on: false, off: true };
    std::thread::scope(|s| {
        s.spawn(|| check("replayed-1", one, expect));
        s.spawn(|| check("replayed-2", two, expect));
    });
}

/// Checks that `forms` are replayed with each of `firsts` for `$B`.
fn behind(name: &str, forms: &[Form], firsts: &[(&str, &str)]) {
    let expect = Expect { on: false, off: true };
    std::thread::scope(|s| {
        for (first_name, first) in firsts {
            s.spawn(move || {
                let forms: Vec<(String, &str)> = forms
                    .iter()
                    .map(|&(src, uses)| {
                        let e = "(($B) + noexcept($N))";
                        (src.replace("$E", e).replace("$B", first), uses)
                    })
                    .collect();
                let forms: Vec<(&str, &str)> = forms.iter().map(|(s, u)| (&**s, *u)).collect();
                check(&format!("{name}-{first_name}"), &forms, expect);
            });
        }
    });
}

#[test]
fn one_behind_what_is_refused_first_is_replayed() {
    behind("behind", BEHIND, &REFUSED_FIRST);
}

#[test]
fn an_expression_of_a_body_is_carried() {
    check("bodies", IN_BODIES, Expect { on: true, off: true });
}

#[test]
fn forms_that_never_have_an_image() {
    check("no-image", NO_IMAGE, Expect { on: false, off: false });
}

#[test]
fn one_in_a_body_the_image_leaves_out_is_replayed() {
    check("left-out", LEFT_OUT, Expect { on: false, off: true });
}

/// With something refused ahead of the expression, and with nothing.
#[test]
fn one_in_a_type_from_a_body_is_replayed() {
    behind("from-a-body", FROM_A_BODY, &[REFUSED_FIRST[0], ("nothing", "1")]);
}

/// A partition's refusal is its own: the unit that exports it has an image.
#[test]
fn a_partition_with_a_deduced_type_is_replayed() {
    let dir = scratch("pseudo-dtor-partition");
    let p = "export module m:p;\nexport {\ntypedef int I;\ntemplate <class T> T *mk();\n\
             template <class T> concept K = true;\n\
             auto g() { return (int (*)[K<int> + noexcept(mk<int>()->I::~I())])nullptr; }\n}\n";
    fs::write(dir.join("p.cppm"), p).unwrap();
    write(&dir, "export module m;\nexport import :p;\n", "void *u() { return g(); }\n");
    let file = format!("-fmodule-file=m:p={}", dir.join("p.pcm").to_str().unwrap());
    let m = format!("-fmodule-file=m={}", dir.join("m.pcm").to_str().unwrap());
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let flags = ["-std=c++20", compat, "-fkiln-written-refs", "-fkiln-bmi-image", "-v"];
        let made = kiln(&dir, &[&flags[..], &["--precompile", "p.cppm", "-o", "p.pcm"]].concat());
        assert!(made.contains("(no declaration image: a qualified"), "{made}");
        let made =
            kiln(&dir, &[&flags[..], &[&file, "--precompile", "m.cppm", "-o", "m.pcm"]].concat());
        assert!(made.contains("with a declaration image"), "{made}");
        let from_image = set(links(&[compat, "-fkiln-bmi-image", &file, &m], &dir, "i.cpp"));
        assert_eq!(from_image, set(links(&[compat, &file, &m], &dir, "i.cpp")), "{compat}");
        assert_eq!((from_image.len(), linked(&from_image)), (1, 1), "{from_image:#?}");
    }
}

/// The refusal is one image's: the next module of the same command has
/// one. The reason is the first refusal's, whichever else follows.
#[test]
fn the_refusal_is_of_one_image() {
    const WHY: &str =
        "(no declaration image: a qualified pseudo-destructor in a type's expression)";
    const LAMBDA: &str = "(no declaration image: a lambda expression in a type)";
    let dir = scratch("pseudo-dtor-refusal");
    let bound = "using A = int[noexcept(mk<int>()->I::~I()) + 1];\n";
    let lambda = "using L = decltype([] {});\n";
    let head = "typedef int I;\ntemplate <class T> T *mk();\n";
    let file = |name: &str, text: &str| {
        fs::write(dir.join(format!("{name}.cppm")), format!("export module {name};\n{text}"))
            .unwrap();
    };
    file("a", &format!("{head}{bound}"));
    file("b", "export inline void g(int *p) { typedef int I; p->I::~I(); }\n");
    file("c", &format!("{head}{bound}{lambda}"));
    file("d", &format!("{head}{lambda}{bound}"));
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        let out = kiln(
            &dir,
            &[
                "-std=c++20",
                compat,
                "-fkiln-written-refs",
                "-fkiln-bmi-image",
                "-v",
                "--precompile",
                "a.cppm",
                "b.cppm",
                "c.cppm",
                "d.cppm",
            ],
        );
        let notes: Vec<&str> = out.lines().filter(|l| l.contains("wrote module file")).collect();
        assert_eq!(notes.len(), 4, "{out}");
        assert!(notes[0].ends_with(WHY), "{notes:#?}");
        assert!(notes[1].contains("with a declaration image"), "{notes:#?}");
        assert!(notes[2].ends_with(WHY), "{notes:#?}");
        assert!(notes[3].ends_with(LAMBDA), "{notes:#?}");
    }
}

/// The image census of a unit without an image says so, though each of
/// its declarations could be carried.
#[test]
fn the_census_of_a_unit_without_an_image() {
    const REFS: &[&str] = &["-fkiln-written-refs"];
    let dir = scratch("pseudo-dtor-census");
    let census = |operand: &str, refs: &[&str]| {
        let text = "export module m;\nexport {\n\
                    typedef int I;\ntemplate <class T> T *mk();\n\
                    template <class T> concept K = true;\n";
        fs::write(dir.join("m.cppm"), format!("{text}using A = int[{operand} + 1];\n}}\n"))
            .unwrap();
        let flags = ["-std=c++20", "-fkiln-bmi-image", "-fkiln-bmi-image-census", "--precompile"];
        kiln(&dir, &[&flags[..], refs, &["m.cppm", "-o", "m.pcm"]].concat())
            .lines()
            .find_map(|l| l.strip_prefix("image census for 'm': "))
            .expect("a census")
            .to_owned()
    };
    let one = "noexcept(mk<int>()->I::~I())";
    let behind = format!("K<int> + {one}");
    for operand in [one, &behind] {
        assert_eq!(census(operand, &[]), "6 top-level declarations, 6 carried, 0 not");
    }
    assert_eq!(census(one, REFS), "no image: a qualified pseudo-destructor in a type's expression");
    assert_eq!(
        census(&behind, REFS),
        "no image: a qualified pseudo-destructor in a body or written form the image leaves out"
    );
}
