//! Rows for `key_spelling_positions.rs`: one for each thing that the comparison
//! of two spellings reads (`kiln_ast::written_refs_named`, spec/ast.md
//! §18.14.13). In a marked row the two runs print one text and differ in
//! the named thing alone, so the row fails when the walk does not read it.

/// Two forms of one expression, in two templates that are declared in two
/// namespaces: what differs, the declarations before them, those in the two
/// namespaces, the forms (`$` is the template's parameter), and whether that
/// marks the record.
pub type Pair = (&'static str, &'static str, [&'static str; 2], [&'static str; 2], bool);
pub const PAIRS: &[Pair] = &[
    (
        "wide integer value",
        "",
        ["", ""],
        ["(__int128)0x1ffffffffffffffff__wb", "(__int128)0x2ffffffffffffffff__wb"],
        true,
    ),
    ("floating value", "", ["", ""], ["1.0", "2.0"], true),
    ("character value", "", ["", ""], ["'a'", "'b'"], true),
    ("string value", "", ["", ""], [r#""ab""#, r#""cd""#], true),
    ("type of an expression", "", ["", ""], ["1", "1L"], true),
    (
        "DeclRef: found through",
        "namespace z { extern int a; }",
        ["using z::a;", "using z::a;"],
        ["a", "a"],
        true,
    ),
    ("DependentScope: name", "", ["", ""], ["$::a", "$::b"], true),
    (
        "DependentScope: template arguments",
        "",
        ["", ""],
        ["$::template a<int>", "$::template a<long>"],
        true,
    ),
    ("DependentMember: object", "", ["", ""], ["$().a", "$(1).a"], true),
    ("DependentMember: arrow", "", ["", ""], ["$().a", "$()->a"], true),
    (
        "DependentMember: template arguments",
        "",
        ["", ""],
        ["$().template a<int>()", "$().template a<long>()"],
        true,
    ),
    ("Lookup: name (nothing found)", "", ["", ""], ["h1($())", "h2($())"], true),
    ("Lookup: declarations", "", ["int h(int);", "long h(int);"], ["h($())", "h($())"], true),
    (
        "Compound: operator",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["z::i -= z::i", "z::i += z::i"],
        true,
    ),
    (
        "Compound: left",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["z::i += z::i", "z::j += z::i"],
        true,
    ),
    (
        "Compound: right",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["z::i += z::i", "z::i += z::j"],
        true,
    ),
    (
        "Conditional: condition",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["z::i ? 1 : 2", "z::j ? 1 : 2"],
        true,
    ),
    (
        "GNU conditional: second",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["z::i ?: 2", "z::i ?: 3"],
        true,
    ),
    (
        "Subscript: base",
        "namespace z { extern int i, j; }namespace z { extern int x[4], y[4]; }",
        ["", ""],
        ["z::x[z::i]", "z::y[z::i]"],
        true,
    ),
    (
        "Subscript: index",
        "namespace z { extern int i, j; }namespace z { extern int x[4], y[4]; }",
        ["", ""],
        ["z::x[z::i]", "z::x[z::j]"],
        true,
    ),
    (
        "member call: callee",
        "namespace z { struct T { int f(int); int g(int); }; extern T t; }",
        ["", ""],
        ["z::t.f(1)", "z::t.g(1)"],
        true,
    ),
    (
        "member call: argument",
        "namespace z { struct T { int f(int); }; extern T t; }",
        ["", ""],
        ["z::t.f(1)", "z::t.f(2)"],
        true,
    ),
    (
        "operator call: callee",
        "namespace z { struct T { }; extern T t, u; int operator+(T, int);
         int operator-(T, int); }",
        ["", ""],
        ["z::t + 1", "z::t - 1"],
        true,
    ),
    (
        "rewritten comparison: operands",
        "namespace z { struct T { }; extern T t, u; bool operator==(T, T);
         int operator<=>(T, T); }",
        ["", ""],
        ["z::t != z::t", "z::t != z::u"],
        true,
    ),
    (
        "rewritten comparison: operator",
        "namespace z { struct T { }; extern T t, u; bool operator==(T, T);
         int operator<=>(T, T); }",
        ["", ""],
        ["z::t < z::t", "z::t > z::t"],
        true,
    ),
    (
        "dependent operator: declarations",
        "namespace z { struct T { }; extern T t; }",
        ["int operator+(z::T, int);", "long operator+(z::T, int);"],
        ["z::t + $()", "z::t + $()"],
        true,
    ),
    (
        "static_cast: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["static_cast<long>(z::i)", "static_cast<long>(z::j)"],
        true,
    ),
    (
        "const_cast: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["const_cast<int *>(&z::i)", "const_cast<int *>(&z::j)"],
        true,
    ),
    (
        "reinterpret_cast: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["reinterpret_cast<char &>(z::i)", "reinterpret_cast<char &>(z::j)"],
        true,
    ),
    (
        "bit cast: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["__builtin_bit_cast(unsigned, z::i)", "__builtin_bit_cast(unsigned, z::j)"],
        true,
    ),
    (
        "dynamic_cast: operand",
        "namespace z { struct V { virtual ~V(); }; struct W : V { }; extern V v, w; }",
        ["", ""],
        ["dynamic_cast<z::W &>(z::v)", "dynamic_cast<z::W &>(z::w)"],
        true,
    ),
    (
        "C cast: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["(z::t)1", "(z::u)1"],
        true,
    ),
    (
        "static_cast: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["static_cast<z::t>(1)", "static_cast<z::u>(1)"],
        true,
    ),
    (
        "const_cast: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["const_cast<z::t *>((int *)0)", "const_cast<z::u *>((int *)0)"],
        true,
    ),
    (
        "reinterpret_cast: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["reinterpret_cast<z::t *>(1L)", "reinterpret_cast<z::u *>(1L)"],
        true,
    ),
    (
        "bit cast: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["__builtin_bit_cast(z::t, 1u)", "__builtin_bit_cast(z::u, 1u)"],
        true,
    ),
    (
        "scalar init: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["z::t()", "z::u()"],
        true,
    ),
    (
        "compound literal: type",
        "namespace z { typedef int t; typedef int u; }namespace z {
         template <class A, class B> struct V { V(int); }; }",
        ["", ""],
        ["(z::t){1}", "(z::u){1}"],
        true,
    ),
    (
        "dynamic_cast: type",
        "namespace z { struct V { virtual ~V(); }; struct W : V { };
         extern V v, w; }namespace z { typedef W t; typedef W u; }",
        ["", ""],
        ["dynamic_cast<z::t &>(z::v)", "dynamic_cast<z::u &>(z::v)"],
        true,
    ),
    ("construct: argument", "", ["", ""], ["z::K(1, 1)", "z::K(1, 2)"], true),
    ("construct: list", "", ["", ""], ["z::K{1, 1}", "z::K(1, 1)"], true),
    (
        "temporary object: type",
        "namespace z { typedef K t; typedef K u; }",
        ["", ""],
        ["z::t(1, 1)", "z::u(1, 1)"],
        true,
    ),
    ("parenthesized union: field", "", ["", ""], ["z::U(1)", "z::U(2)"], true),
    (
        "designator: value",
        "namespace z { template <class T> struct V { int a, b; }; }",
        ["", ""],
        ["z::V<$>{.a = 1}", "z::V<$>{.a = 2}"],
        true,
    ),
    (
        "designator: index",
        "namespace z { template <class T> struct V { int a, b; }; }",
        ["", ""],
        ["(z::V<$>[4]){[1] = {}}", "(z::V<$>[4]){[2] = {}}"],
        true,
    ),
    (
        "designator: range",
        "namespace z { template <class T> struct V { int a, b; }; }",
        ["", ""],
        ["(z::V<$>[4]){[1 ... 2] = {}}", "(z::V<$>[4]){[1 ... 3] = {}}"],
        true,
    ),
    (
        "designator: range start",
        "namespace z { template <class T> struct V { int a, b; }; }",
        ["", ""],
        ["(z::V<$>[4]){[0 ... 2] = {}}", "(z::V<$>[4]){[1 ... 2] = {}}"],
        true,
    ),
    (
        "initializer_list",
        "namespace std { template <class T> struct initializer_list { const T *b;
         decltype(sizeof(0)) n; }; } namespace z { int f(std::initializer_list<int>); }",
        ["", ""],
        ["z::f({1})", "z::f({2})"],
        true,
    ),
    (
        "new: type",
        "namespace z { void *q; typedef int t; typedef int u; }
         void *operator new(decltype(sizeof(0)), z::K &) noexcept;
         void *operator new(decltype(sizeof(0)), z::K &, int) noexcept;
         void *operator new[](decltype(sizeof(0)), z::K &) noexcept;",
        ["", ""],
        ["new z::t", "new z::u"],
        true,
    ),
    ("new: size", "", ["", ""], ["new int[1]", "new int[2]"], true),
    (
        "new: placement",
        "namespace z { void *q; typedef int t; typedef int u; }
         void *operator new(decltype(sizeof(0)), z::K &) noexcept;
         void *operator new(decltype(sizeof(0)), z::K &, int) noexcept;
         void *operator new[](decltype(sizeof(0)), z::K &) noexcept;",
        ["", ""],
        ["new (z::k, 1) int", "new (z::k, 2) int"],
        true,
    ),
    ("new: global", "", ["", ""], ["new int", "::new int"], true),
    (
        "throw: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["(z::i ? 1 : throw 1)", "(z::i ? 1 : throw 2)"],
        true,
    ),
    (
        "pseudo-destructor: object",
        "namespace z { typedef int t; extern int *p, *q; } typedef int t;",
        ["", ""],
        ["(z::p->~t(), 1)", "(z::q->~t(), 1)"],
        true,
    ),
    (
        "pseudo-destructor: type",
        "namespace z { extern int *p; } typedef int t; typedef int u;",
        ["", ""],
        ["(z::p->~t(), 1)", "(z::p->~u(), 1)"],
        true,
    ),
    (
        "pseudo-destructor: qualified",
        "namespace z { extern int *p; } typedef int t; typedef int u;",
        ["", ""],
        ["(z::p->~t(), 1)", "(z::p->t::~t(), 1)"],
        true,
    ),
    ("dependent destructor: name", "", ["", ""], ["($().~a(), 1)", "($().~b(), 1)"], true),
    (
        "destructor: type",
        "typedef z::K t; typedef z::K u;",
        ["", ""],
        ["(z::k.~t(), 1)", "(z::k.~u(), 1)"],
        true,
    ),
    (
        "noexcept: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["noexcept(z::i)", "noexcept(z::j)"],
        true,
    ),
    (
        "typeid: operand",
        "namespace z { extern int i, j; }namespace std { class type_info; }",
        ["", ""],
        ["&typeid(z::i)", "&typeid(z::j)"],
        true,
    ),
    (
        "typeid: type",
        "namespace z { typedef int t; typedef int u; }namespace std { class type_info; }",
        ["", ""],
        ["&typeid(z::t)", "&typeid(z::u)"],
        true,
    ),
    (
        "sizeof or alignof",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t)", "alignof(z::t)"],
        true,
    ),
    ("type trait", "", ["", ""], ["__is_class(z::K)", "__is_object(z::K)"], true),
    (
        "type trait: type",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["__is_same(int, z::t)", "__is_same(int, z::u)"],
        true,
    ),
    (
        "array trait: type",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["__array_rank(z::t[1])", "__array_rank(z::u[1])"],
        true,
    ),
    (
        "array trait: dimension",
        "",
        ["", ""],
        ["__array_extent(int[4], 0)", "__array_extent(int[4], 1)"],
        true,
    ),
    (
        "expression trait",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["__is_lvalue_expr(z::i)", "__is_rvalue_expr(z::i)"],
        true,
    ),
    (
        "expression trait: operand",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["__is_lvalue_expr(z::i)", "__is_lvalue_expr(z::j)"],
        true,
    ),
    (
        "offsetof: member",
        "",
        ["", ""],
        ["__builtin_offsetof(z::M, a)", "__builtin_offsetof(z::M, b)"],
        true,
    ),
    (
        "offsetof: type",
        "namespace z { typedef M t; typedef M u; }",
        ["", ""],
        ["__builtin_offsetof(z::t, a)", "__builtin_offsetof(z::u, a)"],
        true,
    ),
    (
        "offsetof: index",
        "",
        ["", ""],
        ["__builtin_offsetof(z::M, x[1])", "__builtin_offsetof(z::M, x[2])"],
        true,
    ),
    (
        "dependent offsetof: member",
        "namespace z { template <class T> struct O { int m; int n; int x[4]; struct {
         int m; } s; }; }",
        ["", ""],
        ["__builtin_offsetof(z::O<$>, m)", "__builtin_offsetof(z::O<$>, n)"],
        true,
    ),
    (
        "dependent offsetof: type",
        "namespace z { template <class T> struct O { int m; int n; int x[4]; struct {
         int m; } s; }; }",
        ["", ""],
        ["__builtin_offsetof(z::O<$>, m)", "__builtin_offsetof($, m)"],
        true,
    ),
    (
        "concept: argument",
        "namespace z { template <class T, class U> concept c1 = true; }",
        ["", ""],
        ["z::c1<$, int>", "z::c1<$, long>"],
        true,
    ),
    (
        "requires: parameter",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires (z::t a) { a; }", "requires (z::u a) { a; }"],
        true,
    ),
    (
        "requires: nested",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires { requires sizeof($) == 1; }", "requires { requires sizeof($) == 2; }"],
        true,
    ),
    (
        "requires: type",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires { typename $::a; }", "requires { typename $::b; }"],
        true,
    ),
    (
        "requires: compound",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires { { z::i }; }", "requires { { z::j }; }"],
        true,
    ),
    (
        "requires: noexcept",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires { { z::i }; }", "requires { { z::i } noexcept; }"],
        true,
    ),
    (
        "requires: constraint",
        "namespace z { typedef int t; typedef int u; }namespace z { extern
         int i, j; }namespace z { template <class T> concept c1 = true;
         template <class T> concept c2 = true; }",
        ["", ""],
        ["requires { { z::i } -> z::c1; }", "requires { { z::i } -> z::c2; }"],
        true,
    ),
    ("type: qualifiers", "", ["", ""], ["sizeof(int)", "sizeof(const int)"], true),
    ("type: kind", "", ["", ""], ["sizeof(int *)", "sizeof(int &)"], true),
    (
        "type: reference",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t &)", "sizeof(z::u &)"],
        true,
    ),
    (
        "type: rvalue reference",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t &&)", "sizeof(z::u &&)"],
        true,
    ),
    (
        "type: unbounded array",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t(*)[])", "sizeof(z::u(*)[])"],
        true,
    ),
    (
        "type: member pointer: pointee",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t z::K::*)", "sizeof(z::u z::K::*)"],
        true,
    ),
    (
        "type: vector",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        [
            "sizeof(__attribute__((vector_size(8))) z::t)",
            "sizeof(__attribute__((vector_size(8))) z::u)",
        ],
        true,
    ),
    (
        "type: return type",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t(*)())", "sizeof(z::u(*)())"],
        true,
    ),
    (
        "type: parameter type",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(void(*)(z::t))", "sizeof(void(*)(z::u))"],
        true,
    ),
    (
        "type: atomic",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(_Atomic(z::t))", "sizeof(_Atomic(z::u))"],
        true,
    ),
    (
        "type: member pointer: class",
        "namespace z { struct A; struct B; }",
        ["", ""],
        ["sizeof(int z::A::*)", "sizeof(int z::B::*)"],
        true,
    ),
    ("type: array size", "", ["", ""], ["sizeof(int[4])", "sizeof(int[5])"], true),
    (
        "type: dependent array size",
        "",
        ["", ""],
        ["sizeof(int[sizeof($)])", "sizeof(int[sizeof($) + 1])"],
        true,
    ),
    (
        "type: dependent array element",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(z::t[sizeof($)])", "sizeof(z::u[sizeof($)])"],
        true,
    ),
    (
        "type: vector length",
        "",
        ["", ""],
        [
            "sizeof(__attribute__((vector_size(8))) int)",
            "sizeof(__attribute__((vector_size(16))) int)",
        ],
        true,
    ),
    (
        "type: qualified array element",
        "namespace z { typedef int t[4]; typedef int u[4]; }",
        ["", ""],
        ["sizeof(const z::t)", "sizeof(const z::u)"],
        true,
    ),
    (
        "type: function: variadic",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["sizeof(void(*)(int, ...))", "sizeof(void(*)(int))"],
        true,
    ),
    (
        "type: function: parameter ABI",
        "namespace z { extern int i, j; }",
        ["", ""],
        [
            "sizeof(__attribute__((swiftcall)) void (*)(__attribute__((swift_context)) int *))",
            "sizeof(__attribute__((swiftcall)) void (*)(int *))",
        ],
        true,
    ),
    (
        "type: enumeration",
        "namespace z { enum A { }; enum B { }; }",
        ["", ""],
        ["sizeof(z::A)", "sizeof(z::B)"],
        true,
    ),
    (
        "type: qualifier of a class",
        "namespace z { struct X { struct k { }; }; struct A : X { }; struct B : X { }; }",
        ["", ""],
        ["sizeof(z::A::k)", "sizeof(z::B::k)"],
        true,
    ),
    (
        "type: dependent name: keyword",
        "",
        ["", ""],
        ["sizeof(typename $::a)", "sizeof(struct $::a)"],
        true,
    ),
    (
        "type: dependent specialization: name",
        "",
        ["", ""],
        ["sizeof(typename $::template a<int>)", "sizeof(typename $::template b<int>)"],
        true,
    ),
    (
        "type: dependent specialization: argument",
        "",
        ["", ""],
        ["sizeof(typename $::template a<int>)", "sizeof(typename $::template a<long>)"],
        true,
    ),
    (
        "type: dependent specialization: qualifier",
        "",
        ["", ""],
        ["sizeof(typename $::template a<int>)", "sizeof(typename $::c::template a<int>)"],
        true,
    ),
    (
        "type: dependent specialization: keyword",
        "",
        ["", ""],
        ["sizeof(typename $::template a<int>)", "sizeof(struct $::template a<int>)"],
        true,
    ),
    (
        "type: decltype",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["sizeof(decltype(z::i))", "sizeof(decltype(z::j))"],
        true,
    ),
    (
        "type: typeof expression",
        "namespace z { extern int i, j; }",
        ["", ""],
        ["sizeof(__typeof__(z::i))", "sizeof(__typeof__(z::j))"],
        true,
    ),
    (
        "type: typeof type",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(__typeof__(z::t))", "sizeof(__typeof__(z::u))"],
        true,
    ),
    (
        "type: typeof_unqual",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(__typeof__(z::t))", "sizeof(__typeof_unqual__(z::t))"],
        true,
    ),
    (
        "type: transform",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(__add_pointer(z::t))", "sizeof(__remove_pointer(z::t))"],
        true,
    ),
    (
        "type: transform operand",
        "namespace z { typedef int t; typedef int u; }",
        ["", ""],
        ["sizeof(__add_pointer(z::t))", "sizeof(__add_pointer(z::u))"],
        true,
    ),
    (
        "qualifier: namespace",
        "namespace z { template <class T> struct A { }; } namespace y { using z::A; }",
        ["", ""],
        ["sizeof(typename z::A<$>::a)", "sizeof(typename y::A<$>::a)"],
        true,
    ),
    (
        "qualifier: name",
        "",
        ["", ""],
        ["sizeof(typename $::a::x)", "sizeof(typename $::b::x)"],
        true,
    ),
    (
        "qualifier: type",
        "namespace z { struct Q { static int m; }; typedef Q t; typedef Q u; }",
        ["", ""],
        ["z::t::m", "z::u::m"],
        true,
    ),
    (
        "template argument: dependent template",
        "namespace z { template <template <class...> class T> struct X { }; }",
        ["", ""],
        ["sizeof(z::X<$::template a>)", "sizeof(z::X<$::template b>)"],
        true,
    ),
    (
        "template argument: qualifier of a dependent template",
        "namespace z { template <template <class...> class T> struct X { }; }",
        ["", ""],
        ["sizeof(z::X<$::template a>)", "sizeof(z::X<$::b::template a>)"],
        true,
    ),
    (
        "type: alias deduction",
        "namespace z { template <class T> struct A { A(T); };
         template <class T> using B = A<T>; }",
        ["", ""],
        ["z::A(1)", "z::B(1)"],
        true,
    ),
    (
        "type: function: exc value",
        "",
        ["", ""],
        ["sizeof(void(*)() noexcept(true))", "sizeof(void(*)() noexcept(false))"],
        true,
    ),
    (
        "type: elaborated: type",
        "namespace z { struct A { struct k { }; struct l { }; }; }",
        ["", ""],
        ["sizeof(z::A::k)", "sizeof(z::A::l)"],
        true,
    ),
    (
        "constant argument: written type",
        "namespace z { template <int N, class T> extern int v; }",
        ["", ""],
        ["z::v<1, $>", "z::v<1L, $>"],
        true,
    ),
    (
        "default argument built at the use",
        "namespace z { int f(int = __builtin_LINE()); }",
        ["", ""],
        ["z::f()", "z::f()"],
        true,
    ),
    (
        "immediate default argument",
        "namespace z { consteval int c() { return 1; } int f(int = c()); }",
        ["", ""],
        ["z::f()", "z::f()"],
        false,
    ),
    ("dependent delete", "", ["", ""], ["(delete $(), 1)", "(::delete $(), 1)"], true),
    ("dependent delete: operand", "", ["", ""], ["(delete $(), 1)", "(delete $(1), 1)"], true),
    (
        "overloaded member: template arguments",
        "namespace z { struct T { template <class A, class B> int f(B); }; extern T t; }",
        ["", ""],
        ["z::t.f<int>($())", "z::t.f<long>($())"],
        true,
    ),
    (
        "unresolved construct: type (2)",
        "namespace z { template <class T> struct V { V(int); };
         template <class T> using t = V<T>; template <class T> using u = V<T>; }",
        ["", ""],
        ["z::t<$>(1)", "z::u<$>(1)"],
        true,
    ),
    (
        "array bound that depends",
        "",
        ["", ""],
        ["sizeof(int[sizeof(sizeof($))])", "sizeof(int[sizeof(sizeof($ *))])"],
        true,
    ),
    (
        "qualified array: qualifiers",
        "namespace z { typedef int t[4]; }",
        ["", ""],
        ["sizeof(const z::t)", "sizeof(volatile z::t)"],
        true,
    ),
    (
        "overloaded name: qualifier",
        "namespace z { struct B { static int f(int); static int f(char *); };
         struct P : B { }; struct Q : B { }; }",
        ["", ""],
        ["z::P::f($())", "z::Q::f($())"],
        true,
    ),
    (
        "dependent destructor: scope",
        "",
        ["", ""],
        ["($()->$::a::~b(), 1)", "($()->$::c::~b(), 1)"],
        true,
    ),
    (
        "template keyword of a variable",
        "namespace z { template <class T> extern int v; }",
        ["", ""],
        ["z::template v<$>", "z::v<$>"],
        true,
    ),
    (
        "written template arguments",
        "namespace z { typedef int t; template <class T> int f(T); }",
        ["", ""],
        ["z::f<int>(0)", "z::f<z::t>(0)"],
        true,
    ),
    (
        "overloaded member: qualifier",
        "namespace z { struct B { int f(int); int f(char *); };
         struct P : virtual B { }; struct Q : virtual B { }; struct T : P, Q { };
         extern T t; }",
        ["", ""],
        ["z::t.P::f($())", "z::t.Q::f($())"],
        true,
    ),
    (
        "conversion function: dependent type",
        "namespace z { template <class T> struct P; template <class T> using Q = P<T>;
         struct C { template <class T> operator P<T> *(); }; extern C c; }",
        ["", ""],
        ["z::c.operator z::P<$> *()", "z::c.operator z::Q<$> *()"],
        true,
    ),
    (
        "braces: designated against not",
        "namespace z { struct V { int a, b; }; }",
        ["", ""],
        ["z::V{.a = 1, .b = 2}", "z::V{1, .b = 2}"],
        true,
    ),
    ("unary: complement", "namespace z { extern int i, j; }", ["", ""], ["~z::i", "+z::i"], true),
    ("high bits", "", ["", ""], ["0x100000001", "0x200000001"], true),
    ("new: braces of a class", "", ["", ""], ["new z::K(1)", "new z::K{1}"], true),
    ("new: comma list", "", ["", ""], ["new $(1, 2)", "new $(1, 3)"], true),
    (
        "deduced specialization: qualifier",
        "namespace z { struct S0 { template <class T> struct A { A(T); }; };
         struct P : S0 { }; struct Q : S0 { }; }",
        ["", ""],
        ["z::P::A(1)", "z::Q::A(1)"],
        true,
    ),
    (
        "namespace alias",
        "namespace z { template <class T> struct V; } namespace z1 = z; namespace z2 = z;",
        ["", ""],
        ["z1::V<$>::n", "z2::V<$>::n"],
        true,
    ),
    (
        "temporary with a destructor",
        "namespace z { struct D { D(); D(int); ~D(); int m; }; }",
        ["", ""],
        ["z::D(1).m", "z::D(2).m"],
        true,
    ),
];

/// Whole units: what differs, the C++ level, the unit, and whether that marks
/// the record. `$A:X$` stands for a use of the key by the template parameter
/// `A` that prints `...` for the expression `X`.
pub const UNITS: &[(&str, u32, &str, bool)] = &[
    (
        "a trait's answer: class complete now",
        20,
        "struct B0; struct D0; template <class A> $A:__is_convertible(D0 *, B0 *)$ f(A &&);
         struct B0 { int b; }; struct D0 : B0 { int d; };
         template <class R> $R:__is_convertible(D0 *, B0 *)$ g(R &&);",
        true,
    ),
    (
        "answer of noexcept: class complete now",
        20,
        "struct I0; extern I0 *i0; template <class A> $A:noexcept(delete i0)$ f(A &&);
         struct I0 { ~I0() noexcept(false); };
         template <class R> $R:noexcept(delete i0)$ g(R &&);",
        true,
    ),
    (
        "function that delete calls: class complete now",
        20,
        "struct J0; extern J0 *j0; template <class A> $A:(delete j0, 1)$ f(A &&);
         struct J0 { void operator delete(void *); };
         template <class R> $R:(delete j0, 1)$ g(R &&);",
        true,
    ),
    (
        "C cast: class complete now",
        20,
        "struct B0; struct D0; extern B0 *b0;template <class A> $A:(D0 *)b0$ f(A &&);
         struct X0 { int x; }; struct B0 { int b; }; struct D0 : X0, B0 { };
         template <class R> $R:(D0 *)b0$ g(R &&);",
        true,
    ),
    (
        "default argument of a block-scope declaration",
        20,
        "int h(int);
         inline void f() { int h(int = 1); auto l = []<class A>(A) { return sizeof($A:h()$);
         }; }
         inline void g() { int h(int = 2); auto l = []<class R>(R) { return sizeof($R:h()$);
         }; }",
        true,
    ),
    (
        "fp_round",
        20,
        "extern double a;
         #pragma STDC FENV_ROUND FE_UPWARD
         template <class A> $A:a + 1.0$ f(A &&);
         #pragma STDC FENV_ROUND FE_DOWNWARD
         template <class R> $R:a + 1.0$ g(R &&);",
        true,
    ),
    (
        "fp_env",
        20,
        "extern double a;
         #pragma STDC FENV_ACCESS ON
         template <class A> $A:a + 1.0$ f(A &&);
         #pragma STDC FENV_ACCESS OFF
         template <class R> $R:a + 1.0$ g(R &&);",
        true,
    ),
    (
        "this, implicit",
        20,
        "struct P { int i; template <class A> void f(A) { $A:i$ *v = 0; }
         template <class A> void g(A) { $A:this->i$ *v = 0; } };
         inline void use(P p) { p.f(0); p.g(0); }",
        true,
    ),
    (
        "fold: operator",
        26,
        "template <class A, int... N> $A:(N + ...)$ f(A);
         template <class A, int... N> $A:(N * ...)$ g(A);",
        true,
    ),
    (
        "fold: pattern",
        26,
        "template <class A, int... N> $A:(N + ...)$ f(A);
         template <class A, int... N> $A:(-N + ...)$ g(A);",
        true,
    ),
    (
        "fold: side",
        26,
        "template <class A, int... N> $A:(N + ...)$ f(A);
         template <class A, int... N> $A:(... + N)$ g(A);",
        true,
    ),
    (
        "fold: initial value",
        26,
        "template <class A, int... N> $A:(N + ... + 1)$ f(A);
         template <class A, int... N> $A:(N + ... + 2)$ g(A);",
        true,
    ),
    (
        "type: pack expansion: pattern",
        26,
        "namespace z { template <class...> struct L { }; }
         template <class A, class... U> $A:sizeof(z::L<U...>)$ f(A, U...);
         template <class A, class... U> $A:sizeof(z::L<U *...>)$ g(A, U...);",
        true,
    ),
    (
        "type: unresolved using",
        20,
        "namespace z { template <class T> struct V { }; }
         template <class T> struct P : z::V<T> { using typename z::V<T>::t;
         template <class A> $A:sizeof(t)$ f(A); };
         template <class T> struct Q : z::V<T> { using typename z::V<T>::t;
         template <class A> $A:sizeof(t)$ f(A); };",
        true,
    ),
    (
        "DependentMember: found by the using owner",
        20,
        "template <class T> struct P : T { using T::h; template <class A> auto f(A a) ->
         $A:h(A())$; };
         template <class T> struct Q : T { using T::h; template <class A> auto f(A a) ->
         $A:h(A())$; };",
        true,
    ),
    (
        "new: operator delete, a template before",
        20,
        "template <class T> void *operator new(decltype(sizeof(0)), T &) noexcept;
         template <class T> void operator delete(void *, T &) noexcept;template <class A>
         $A:new (z::k) int$ f(A &&);
         void operator delete(void *, z::K &) noexcept;
         template <class R> $R:new (z::k) int$ g(R &&);",
        true,
    ),
    (
        "new: operator new, a template before",
        20,
        "template <class T> void *operator new(decltype(sizeof(0)), T &) noexcept;template
         <class A> $A:new (z::k) int$ f(A &&);
         void *operator new(decltype(sizeof(0)), z::K &) noexcept;
         template <class R> $R:new (z::k) int$ g(R &&);",
        true,
    ),
    (
        "instantiated: union member",
        26,
        "template <class A, class U> $A:z::U{.a = U()}$ f(A); template <class A, class U>
         $A:z::U{.b = U()}$ g(A);
         decltype(f<int, int>(0)) *cf; decltype(g<int, int>(0)) *cg;",
        true,
    ),
    (
        "instantiated: which pack of one length",
        20,
        "namespace z { template <class...> struct L { }; }
         template <class A, class... T, class... U> $A:sizeof...(T)$
         f(A, z::L<T...>, z::L<U...>); template <class A, class... T, class... U>
         $A:sizeof...(U)$ g(A, z::L<T...>, z::L<U...>);
         decltype(f(0, z::L<int>(), z::L<int>())) *cf;
         decltype(g(0, z::L<int>(), z::L<int>())) *cg;",
        true,
    ),
    (
        "instantiated: element of which pack",
        26,
        "namespace z { template <int...> struct L { }; }
         template <class A, int... T, int... U> $A:T...[0] + 0$
         f(A, z::L<T...>, z::L<U...>); template <class A, int... T, int... U>
         $A:U...[0] + 0$ g(A, z::L<T...>, z::L<U...>);
         decltype(f(0, z::L<1>(), z::L<1>())) *cf; decltype(g(0, z::L<1>(), z::L<1>())) *cg;",
        true,
    ),
    (
        "instantiated: index of the element",
        26,
        "namespace z { template <int...> struct L { }; }
         template <class A, int... T> $A:T...[0] + 0$ f(A, z::L<T...>);
         template <class A, int... T> $A:T...[1] + 0$ g(A, z::L<T...>);
         decltype(f(0, z::L<1, 1>())) *cf; decltype(g(0, z::L<1, 1>())) *cg;",
        true,
    ),
    (
        "sizeof...: type of the pack",
        20,
        "template <class A, int... N> $A:sizeof...(N)$ f(A);
         template <class A, long... N> $A:sizeof...(N)$ g(A);",
        true,
    ),
    (
        "parameter: reference",
        20,
        "template <class A> auto f(A, int n) -> $A:n$;
         template <class A> auto g(A, int &n) -> $A:n$;",
        true,
    ),
    (
        "parameter: position",
        20,
        "template <class A> auto f(A, int n, int) -> $A:n$;
         template <class A> auto g(A, int, int n) -> $A:n$;",
        true,
    ),
    (
        "parameter: depth",
        20,
        "template <class A> auto f(int n, A) -> $A:requires (int m) { n; }$;
         template <class A> auto g(int m, A) -> $A:requires (int n) { n; }$;",
        true,
    ),
    (
        "type parameter: pack",
        20,
        "namespace z { int f(...); }
         template <class A, class U, class... V> $A:z::f(sizeof(V) + sizeof(U)...)$
         f(A, U, V...);
         template <class A, class... U> $A:z::f(sizeof(U) + sizeof(U)...)$ g(A, U...);",
        true,
    ),
    (
        "type: pack index: pack",
        26,
        "template <class A, class... T, class... U> $A:sizeof(T...[0])$ f(A,
         void (*)(T...), void (*)(U...));
         template <class A, class... T, class... U> $A:sizeof(U...[0])$ g(A,
         void (*)(T...), void (*)(U...));",
        true,
    ),
    (
        "member of another current instantiation: declared between",
        20,
        "template <class T> struct P { int h(int); static P p(); template <class A> auto
         f(A a) -> $A:p().h(A())$; long h(char *); template <class A> auto g(A a) ->
         $A:p().h(A())$; };",
        false,
    ),
    (
        "operator of a class: declared between",
        20,
        "struct P { int operator+(int); static P &p(); template <class A> static auto
         f(A a) -> $A:p() + A()$; long operator+(char *); template <class A> static auto
         g(A a) -> $A:p() + A()$; };",
        false,
    ),
    (
        "functional cast: class complete now",
        20,
        "struct B1; struct D1; typedef D1 *dp; extern B1 *b1;template <class A> $A:dp(b1)$
         f(A &&);
         struct X1 { int x; }; struct B1 { int b; }; struct D1 : X1, B1 { };
         template <class R> $R:dp(b1)$ g(R &&);",
        true,
    ),
    (
        "deduced class: integer value",
        26,
        "namespace z { template <auto N> struct V { }; template <auto N> V<N> mk();
         template <class T> struct A { }; template <class T> A<T> ma();
         template <class... T> struct L { }; template <class... T> L<T...> ml();
         template <class T> struct B { }; template <class T> B<T> mb(); }
         template <class A, class U> $A:sizeof(U)$ f(A, U);
         template <class A, class U> $A:sizeof(U)$ g(A, U);
         decltype(f(0, z::mk<1>())) *cf; decltype(g(0, z::mk<2>())) *cg;",
        true,
    ),
    (
        "deduced class: bool value",
        26,
        "namespace z { template <auto N> struct V { }; template <auto N> V<N> mk();
         template <class T> struct A { }; template <class T> A<T> ma();
         template <class... T> struct L { }; template <class... T> L<T...> ml();
         template <class T> struct B { }; template <class T> B<T> mb(); }
         template <class A, class U> $A:sizeof(U)$ f(A, U);
         template <class A, class U> $A:sizeof(U)$ g(A, U);
         decltype(f(0, z::mk<true>())) *cf; decltype(g(0, z::mk<false>())) *cg;",
        true,
    ),
    (
        "deduced class: type of another value",
        26,
        "namespace z { template <auto N> struct V { }; template <auto N> V<N> mk();
         template <class T> struct A { }; template <class T> A<T> ma();
         template <class... T> struct L { }; template <class... T> L<T...> ml();
         template <class T> struct B { }; template <class T> B<T> mb(); }
         template <class A, class U> $A:sizeof(U)$ f(A, U);
         template <class A, class U> $A:sizeof(U)$ g(A, U);
         decltype(f(0, z::mk<(int *)nullptr>())) *cf;
         decltype(g(0, z::mk<(long *)nullptr>())) *cg;",
        true,
    ),
    (
        "deduced class: template",
        26,
        "namespace z { template <auto N> struct V { }; template <auto N> V<N> mk();
         template <class T> struct A { }; template <class T> A<T> ma();
         template <class... T> struct L { }; template <class... T> L<T...> ml();
         template <class T> struct B { }; template <class T> B<T> mb(); }
         template <class A, class U> $A:sizeof(U)$ f(A, U);
         template <class A, class U> $A:sizeof(U)$ g(A, U);
         decltype(f(0, z::ma<int>())) *cf; decltype(g(0, z::mb<int>())) *cg;",
        true,
    ),
    (
        "deduced class: pack length",
        26,
        "namespace z { template <auto N> struct V { }; template <auto N> V<N> mk();
         template <class T> struct A { }; template <class T> A<T> ma();
         template <class... T> struct L { }; template <class... T> L<T...> ml();
         template <class T> struct B { }; template <class T> B<T> mb(); }
         template <class A, class U> $A:sizeof(U)$ f(A, U);
         template <class A, class U> $A:sizeof(U)$ g(A, U);
         decltype(f(0, z::ml<int>())) *cf; decltype(g(0, z::ml<int, int>())) *cg;",
        true,
    ),
    (
        "instantiated: value of a parameter",
        26,
        "template <class A, int N> $A:N + 0$ f(A); template <class A, int N> $A:N + 0$ g(A);
         decltype(f<int, 1>(0)) *cf; decltype(g<int, 2>(0)) *cg;",
        true,
    ),
    (
        "instantiated: value of a pack element",
        26,
        "namespace z { template <int...> struct L { }; }
         template <class A, int... T> $A:T...[0] + 0$ f(A, z::L<T...>);
         template <class A, int... T> $A:T...[0] + 0$ g(A, z::L<T...>);
         decltype(f(0, z::L<1, 1>())) *cf; decltype(g(0, z::L<2, 1>())) *cg;",
        true,
    ),
    (
        "template template parameter: which pack",
        20,
        "namespace z { template <template <class> class...> struct L { }; }
         template <class A, template <class> class... X> struct P {
         template <template <class> class... Y> static $A:sizeof(z::L<X...>)$ f(A);
         template <template <class> class... Y> static $A:sizeof(z::L<Y...>)$ g(A); };",
        true,
    ),
    (
        "template template parameter: default argument",
        20,
        "template <class A, template <class = int> class X> $A:sizeof(X<>)$ f(A);
         template <class A, template <class = long> class X> $A:sizeof(X<>)$ g(A);",
        true,
    ),
    (
        "type: pack index: index",
        26,
        "template <class A, class... T> $A:sizeof(T...[0])$ f(A, T...);
         template <class A, class... T> $A:sizeof(T...[1])$ g(A, T...);",
        true,
    ),
    (
        "typedef: one type",
        20,
        "struct P { typedef int t; template <class A> static $A:(t *)0$ f(A); };
         struct Q { typedef int t; template <class A> static $A:(t *)0$ f(A); };",
        false,
    ),
    (
        "typedef: alignment",
        20,
        "struct P { typedef int t __attribute__((aligned(1))); template <class A> static
         $A:sizeof(t)$ f(A); }; struct Q { typedef
         int t __attribute__((aligned(16))); template <class A> static $A:sizeof(t)$ f(A); };",
        true,
    ),
    (
        "typedef: type only",
        20,
        "struct P { typedef int t; template <class A> static $A:sizeof(t)$ f(A); };
         struct Q { typedef long t; template <class A> static $A:sizeof(t)$ f(A); };",
        true,
    ),
    (
        "instantiated: requires, place",
        26,
        "namespace z { struct T { int t; }; }
         template <class A, class U> $A:requires { U().t; }$ f(A);
         template <class A, class U> $A:requires { U().u; }$ g(A);
         decltype(f<int, int>(0)) *cf; decltype(g<int, int>(0)) *cg;",
        true,
    ),
];

/// Units that an edit of one declaration parts: what of the edited program's
/// meaning differs, the unit, and whether the record is marked. The parameters
/// are `@1` and `@2`, once under two names and once under one.
pub const EDITS: &[(&str, &str, bool)] = &[
    (
        "the set found for `+`, `sizeof` of the result",
        "namespace z { struct K { }; extern K k; }
         namespace p { char operator+(z::K, int);
         template <class @1> bs<firstn<@1, sizeof(z::k + @1())>> f(@1); }
         namespace q { long operator+(z::K, int);
         template <class @2> bs<firstn<@2, sizeof(z::k + @2())>> f(@2); }",
        true,
    ),
    (
        "the set found for `<<`",
        "namespace z { struct K { }; extern K k; }
         namespace p { char operator<<(z::K, int);
         template <class @1> bs<firstn<@1, sizeof(z::k << @1())>> f(@1); }
         namespace q { long operator<<(z::K, int);
         template <class @2> bs<firstn<@2, sizeof(z::k << @2())>> f(@2); }",
        true,
    ),
    (
        "the set found for `==`",
        "namespace z { struct K { }; extern K k; }
         namespace p { char operator==(z::K, int);
         template <class @1> bs<firstn<@1, sizeof(z::k == @1())>> f(@1); }
         namespace q { long operator==(z::K, int);
         template <class @2> bs<firstn<@2, sizeof(z::k == @2())>> f(@2); }",
        true,
    ),
    (
        "the set found for `+=`",
        "namespace z { struct K { }; extern K k; }
         namespace p { char operator+=(z::K &, int);
         template <class @1> bs<firstn<@1, sizeof(z::k += @1())>> f(@1); }
         namespace q { long operator+=(z::K &, int);
         template <class @2> bs<firstn<@2, sizeof(z::k += @2())>> f(@2); }",
        true,
    ),
    (
        "the set found for a unary `-`",
        "namespace z { template <class T> struct KT { }; }
         namespace p { template <class T> char operator-(z::KT<T>);
         template <class @1> bs<firstn<@1, sizeof(-z::KT<@1>())>> f(@1); }
         namespace q { template <class T> long operator-(z::KT<T>);
         template <class @2> bs<firstn<@2, sizeof(-z::KT<@2>())>> f(@2); }",
        true,
    ),
    (
        "the set found for an operator in a requirement",
        "namespace z { struct K { }; extern K k; }
         namespace p { char operator+(z::K, int);
         template <class @1> bs<firstn<@1, requires { z::k + @1(); }>> f(@1); }
         namespace q { long operator+(z::K, int);
         template <class @2> bs<firstn<@2, requires { z::k + @2(); }>> f(@2); }",
        true,
    ),
    (
        "the set found for a call",
        "namespace p { char h(int); template <class @1> bs<firstn<@1, sizeof(h(@1()))>>
         f(@1); }
         namespace q { long h(int); template <class @2> bs<firstn<@2, sizeof(h(@2()))>>
         f(@2); }",
        true,
    ),
    (
        "the `==` a `!=` is made of, its `noexcept`",
        "namespace z { struct K { }; extern K k; }
         namespace p { bool operator==(z::K, z::K) noexcept;
         template <class @1> bs<firstn<@1, noexcept(z::k != z::k) + sizeof(@1)>> f(@1); }
         namespace q { bool operator==(z::K, z::K);
         template <class @2> bs<firstn<@2, noexcept(z::k != z::k) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "the `<=>` a `<` is made of, its `noexcept`",
        "namespace z { struct K { }; extern K k; }
         namespace p { int operator<=>(z::K, z::K) noexcept;
         template <class @1> bs<firstn<@1, noexcept(z::k < z::k) + sizeof(@1)>> f(@1); }
         namespace q { int operator<=>(z::K, z::K);
         template <class @2> bs<firstn<@2, noexcept(z::k < z::k) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "the `==` found for a dependent `!=`",
        "namespace z { struct K { }; extern K k; }
         namespace p { template <class T> bool operator==(z::K, T) noexcept;
         template <class @1> bs<firstn<@1, noexcept(z::k != @1())>> f(@1); }
         namespace q { template <class T> bool operator==(z::K, T);
         template <class @2> bs<firstn<@2, noexcept(z::k != @2())>> f(@2); }",
        true,
    ),
    (
        "the `==` itself",
        "namespace z { struct K { }; extern K k; }
         namespace p { bool operator==(z::K, z::K) noexcept;
         template <class @1> bs<firstn<@1, noexcept(z::k == z::k) + sizeof(@1)>> f(@1); }
         namespace q { bool operator==(z::K, z::K);
         template <class @2> bs<firstn<@2, noexcept(z::k == z::k) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "the class of `*this`, its `sizeof`",
        "struct P { int i; template <class @1> void
         f(@1) { bs<firstn<@1, sizeof(*this) + sizeof(@1)>> *x = 0; } };
         struct Q { long i; template <class @2> void
         f(@2) { bs<firstn<@2, sizeof(*this) + sizeof(@2)>> *x = 0; } };
         inline void u(P p, Q q) { p.f(0); q.f(0); }",
        true,
    ),
    (
        "the class of `this`",
        "void g(void *) noexcept;
         struct P { int i; template <class @1> void
         f(@1) { bs<firstn<@1, noexcept(g(this)) + sizeof(@1)>> *x = 0; } };
         struct Q { long i; template <class @2> void
         f(@2) { bs<firstn<@2, noexcept(g(this)) + sizeof(@2)>> *x = 0; } };
         inline void u(P p, Q q) { p.f(0); q.f(0); }",
        true,
    ),
    (
        "the member functions found in the current instantiation",
        "template <class T> struct P { char h(int); char h(char *);
         template <class @1> auto f(@1) -> bs<firstn<@1, sizeof(h(@1()))>>; };
         template <class T> struct Q { long h(int); long h(char *);
         template <class @2> auto f(@2) -> bs<firstn<@2, sizeof(h(@2()))>>; };",
        true,
    ),
    (
        "the base a `using` names a member of",
        "template <class T> struct B1 { char h(int); }; template <class T> struct B2 {
         long h(int); };
         template <class T> struct P : B1<T> { using B1<T>::h; template <class @1> auto
         f(@1) -> bs<firstn<@1, sizeof(h(@1()))>>; };
         template <class T> struct Q : B2<T> { using B2<T>::h; template <class @2> auto
         f(@2) -> bs<firstn<@2, sizeof(h(@2()))>>; };",
        true,
    ),
    (
        "the type of a literal, `_BitInt(2)` or `int`",
        "template <class @1> bs<firstn<@1, sizeof(1__wb) + sizeof(@1)>> f(@1);
         template <class @2> bs<firstn<@2, sizeof(1) + sizeof(@2)>> g(@2);",
        true,
    ),
    (
        "the type of a literal, `unsigned _BitInt(1)` or `int`",
        "template <class @1> bs<firstn<@1, sizeof(1__uwb) + sizeof(@1)>> f(@1);
         template <class @2> bs<firstn<@2, sizeof(1) + sizeof(@2)>> g(@2);",
        true,
    ),
    (
        "`alignof` of a typedef",
        "namespace p { typedef int t __attribute__((aligned(16)));
         template <class @1> bs<firstn<@1, alignof(t) + sizeof(@1)>> f(@1); }
         namespace q { typedef int t;
         template <class @2> bs<firstn<@2, alignof(t) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of a typedef of an aligned one",
        "namespace p { typedef int u __attribute__((aligned(16))); typedef u t;
         template <class @1> bs<firstn<@1, alignof(t) + sizeof(@1)>> f(@1); }
         namespace q { typedef int t;
         template <class @2> bs<firstn<@2, alignof(t) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of what a typedef of a pointer to an aligned one points to",
        "namespace p { typedef int u __attribute__((aligned(16))); typedef u *t;
         template <class @1> bs<firstn<@1, alignof(decltype(*t())) + sizeof(@1)>> f(@1); }
         namespace q { typedef int *t;
         template <class @2> bs<firstn<@2, alignof(decltype(*t())) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of what a typedef of a pointer to a function returns",
        "namespace p { typedef int u __attribute__((aligned(16))); typedef u (*t)();
         template <class @1> bs<firstn<@1, alignof(decltype(t()())) + sizeof(@1)>> f(@1); }
         namespace q { typedef int (*t)();
         template <class @2> bs<firstn<@2, alignof(decltype(t()())) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of what a typedef of a function type returns",
        "namespace p { typedef int u __attribute__((aligned(16))); typedef u t();
         template <class @1> bs<firstn<@1, alignof(decltype(((t *)0)())) + sizeof(@1)>> f(@1); }
         namespace q { typedef int t();
         template <class @2> bs<firstn<@2, alignof(decltype(((t *)0)())) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of a typedef of an alias template of an aligned one",
        "namespace p { template <class T> using v = T;
         typedef int u __attribute__((aligned(16))); typedef v<u> *t;
         template <class @1> bs<firstn<@1, alignof(decltype(*t())) + sizeof(@1)>> f(@1); }
         namespace q { template <class T> using v = T;
         typedef v<int> *t;
         template <class @2> bs<firstn<@2, alignof(decltype(*t())) + sizeof(@2)>> f(@2); }",
        true,
    ),
    (
        "`alignof` of a function parameter",
        "namespace p { typedef int t __attribute__((aligned(16)));
         template <class @1> auto f(@1, t x) -> bs<firstn<@1, alignof(x) + sizeof(@1)>>; }
         namespace q { typedef int t;
         template <class @2> auto f(@2, t x) -> bs<firstn<@2, alignof(x) + sizeof(@2)>>; }",
        true,
    ),
    (
        "`alignof` of a function parameter's type",
        "namespace p { typedef int t __attribute__((aligned(16)));
         template <class @1> auto f(@1, t x) -> bs<firstn<@1, alignof(decltype(x)) + sizeof(@1)>>; }
         namespace q { typedef int t;
         template <class @2> auto f(@2, t x) -> bs<firstn<@2, alignof(decltype(x)) + sizeof(@2)>>; }",
        true,
    ),
    (
        "`alignof` of what a function parameter points to",
        "namespace p { typedef int u __attribute__((aligned(16))); typedef u *t;
         template <class @1> auto f(@1, t x) -> bs<firstn<@1, alignof(*x) + sizeof(@1)>>; }
         namespace q { typedef int *t;
         template <class @2> auto f(@2, t x) -> bs<firstn<@2, alignof(*x) + sizeof(@2)>>; }",
        true,
    ),
    (
        "nothing: a function parameter with an attribute that changes no answer",
        "namespace p { typedef int t;
         template <class @1> auto f(@1, t x) -> bs<firstn<@1, alignof(x) + sizeof(@1)>>; }
         namespace q { typedef int t __attribute__((unused));
         template <class @2> auto f(@2, t x) -> bs<firstn<@2, alignof(x) + sizeof(@2)>>; }",
        false,
    ),
    (
        "`nodebug`, which changes no answer",
        "namespace p { using t __attribute__((nodebug)) = int;
         template <class @1> bs<firstn<@1, alignof(t) + sizeof(@1)>> f(@1); }
         namespace q { using t = int;
         template <class @2> bs<firstn<@2, alignof(t) + sizeof(@2)>> f(@2); }",
        false,
    ),
    (
        "nothing: a parameter of a redeclaration",
        "char h(int);
         template <class @1> auto f(@1 a) -> bs<firstn<@1, sizeof(h(a))>>;
         template <class @2> auto f(@2 a) -> bs<firstn<@2, sizeof(h(a))>>;
         using X = decltype(f(0));",
        false,
    ),
    (
        "nothing: a parameter of a friend redeclaration",
        "char h(int);
         template <class @1> auto f(@1 a) -> bs<firstn<@1, sizeof(h(a))>>;
         struct K { template <class @2> friend auto
         f(@2 a) -> bs<firstn<@2, sizeof(h(a))>>; };
         using X = decltype(f(0));",
        false,
    ),
    (
        "nothing: a parameter of a definition outside the class",
        "char h(int);
         struct K { template <class @1> static auto
         f(@1 a) -> bs<firstn<@1, sizeof(h(a))>>; };
         template <class @2> auto K::f(@2 a) -> bs<firstn<@2, sizeof(h(a))>> { return {}; }
         using X = decltype(K::f(0));",
        false,
    ),
    (
        "nothing: a parameter of a requires-expression in a redeclaration",
        "char h(int);
         template <class @1> auto f(@1 a) -> bs<firstn<@1, requires(@1 b) { h(b); }>>;
         template <class @2> auto f(@2 a) -> bs<firstn<@2, requires(@2 b) { h(b); }>>;
         using X = decltype(f(0));",
        false,
    ),
    (
        "the class of a pointer to member",
        "namespace p { struct k { int a; }; template <class @1> bs<first<@1, int k::*>>
         f(@1); }
         namespace q { struct k { long a; }; template <class @2> bs<first<@2, int k::*>>
         f(@2); }",
        true,
    ),
    (
        "the type a trait asks about",
        "namespace p { struct k { int a; };
         template <class @1> bs<firstn<@1, __is_same(k, @1)>> f(@1); }
         namespace q { struct k { long a; };
         template <class @2> bs<firstn<@2, __is_same(k, @2)>> f(@2); }",
        true,
    ),
    (
        "the type a `new` makes",
        "namespace p { struct k { int a; };
         template <class @1> bs<firstn<@1, sizeof(new k[sizeof(@1)])>> f(@1); }
         namespace q { struct k { long a; };
         template <class @2> bs<firstn<@2, sizeof(new k[sizeof(@2)])>> f(@2); }",
        true,
    ),
    (
        "the type of a cast",
        "namespace p { struct k { int a; };
         template <class @1> bs<firstn<@1, sizeof((k *)@1())>> f(@1); }
         namespace q { struct k { long a; };
         template <class @2> bs<firstn<@2, sizeof((k *)@2())>> f(@2); }",
        true,
    ),
    (
        "the class in an exception specification",
        "namespace p { struct k { int a; };
         template <class @1> bs<first<@1, void() noexcept(sizeof(k) == sizeof(@1))>> f(@1); }
         namespace q { struct k { long a; };
         template <class @2> bs<first<@2, void() noexcept(sizeof(k) == sizeof(@2))>> f(@2); }",
        true,
    ),
];
