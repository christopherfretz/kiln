// A conversion that is looked for and not performed reads a class that no
// record of the key names. The key counts one miss for it and is not
// certified, whether it failed or was satisfied (WP-6409, spec/ast.md
// 18.14.11). In each pair the second class has one function more, or another
// form of it, and that changes the answer.
// [over.match.copy], [over.match.conv], [over.match.list], [conv]/5.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: conversion-class-unrecorded.refs

struct P0 { P0(void *); };
struct P1 { P1(void *); P1(int); };
template <class P> struct Of { void pick(P); void operator+(P); static P mk(); };
struct H0 { void pick(P0); void operator+(P0); static P0 mk(); };
struct H1 { void pick(P1); void operator+(P1); static P1 mk(); };

// A parameter: nothing names `P0`. `P1` has the row of its constructor.
template <class Q> concept Param = requires(Q &x) { x.pick(1); };
static_assert(!Param<H0> && Param<H1>);
// The argument `Of<P0>` names `P0`, so the first answer is certified too.
static_assert(!Param<Of<P0>> && Param<Of<P1>>);

// The same in a deduction.
template <class Q> char ret(Q &x, int, decltype(x.pick(1)) (*)() = nullptr);
template <class Q> int ret(Q &, long);
static_assert(sizeof(ret(*(H0 *)nullptr, 0)) == sizeof(int));
static_assert(sizeof(ret(*(H1 *)nullptr, 0)) == 1);

// An operand, a braced list and an initializer.
template <class Q> concept Operand = requires(Q &x) { x + 1; };
template <class Q> concept List = requires(Q &x) { x.pick({1}); };
template <class Q> concept Init = requires { new decltype(Q::mk())(1); };
static_assert(!Operand<H0> && Operand<H1>);
static_assert(!List<H0> && List<H1>);
static_assert(!Init<H0> && Init<H1>);

// Satisfied: the overload that loses reads `P0`, and `P1` makes the call
// ambiguous.
struct S { S(int); };
struct L0 { void pick(S); void pick(P0); };
struct L1 { void pick(S); void pick(P1); };
static_assert(Param<L0> && !Param<L1>);

// Later checks of the chosen function: access, narrowing, a constant
// expression.
class A0 { A0(int); public: A0(void *); };
struct K0 { void pick(A0); };
static_assert(!Param<K0>);
struct N0 { N0(int); };
struct N1 { N1(long); };
struct M0 { void pick(N0); static long l(); };
struct M1 { void pick(N1); static long l(); };
template <class Q> concept Narrow = requires(Q &x) { x.pick({Q::l()}); };
static_assert(!Narrow<M0> && Narrow<M1>);
struct C0 { operator int() const { return 1; } };
struct C1 { constexpr operator int() const { return 1; } };
struct V0 { static constexpr C0 s{}; };
struct V1 { static constexpr C1 s{}; };
template <int> struct Z {};
template <class Q> char con(Q &, int, decltype(Z<Q::s>()) (*)() = nullptr);
template <class Q> int con(Q &, long);
static_assert(sizeof(con(*(V0 *)nullptr, 0)) == sizeof(int));
static_assert(sizeof(con(*(V1 *)nullptr, 0)) == 1);

// A contextual `bool`.
struct B0 {};
struct B1 { operator bool() const; };
struct T0 { static B0 mk(); };
struct T1 { static B1 mk(); };
template <class Q> concept Bool = requires { Q::mk() ? 1 : 2; };
static_assert(!Bool<T0> && Bool<T1>);
