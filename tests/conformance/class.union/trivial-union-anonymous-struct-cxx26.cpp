// [class.default.ctor]/3, [class.dtor]/7-8 (P3074R7, C++26) for an
// anonymous struct member of a union (the clang/GCC extension): one without
// default member initializers is a variant member like any other, so its
// non-trivial default constructor or destructor leaves the union's trivial
// and not deleted, and the union's default constructor begins no member's
// lifetime. One whose members have default member initializers is
// initialized by the union's default constructor and keeps it non-trivial
// (WP-4327; anonymous-struct-default-member-init-constexpr-cxx26.cpp in
// class.union.anon). Neither clang 22 nor GCC 16.1 implements P3074
// (spec/sema-class.md §4.2).
//@ skip(clang): clang 22 does not implement P3074 (trivial unions)
//@ std: c++26
//@ expect: compile-ok
//@ strict-diags
struct S { int *p; constexpr S(int v) : p(new int(v)) {} constexpr ~S() { delete p; } };
struct NT { int v; constexpr NT() : v(61) {} };
union P1 { struct { NT n; }; int i; };
static_assert(__is_trivially_constructible(P1));
static_assert(__is_trivially_destructible(P1));
union P2 { struct { S s; int k; }; int i; };
static_assert(__is_trivially_constructible(P2));
static_assert(__is_trivially_destructible(P2));
struct P3 { union { struct { S s; }; int i; }; };
static_assert(__is_trivially_constructible(P3));
static_assert(__is_trivially_destructible(P3));
P1 p1;
P2 p2;
P3 p3;
constexpr int f() { P1 p; p.i = 3; return p.i; }
static_assert(f() == 3);

union Q1 { struct { NT n; int m = 1; }; int i; };
static_assert(!__is_trivially_constructible(Q1));
static_assert(__is_trivially_destructible(Q1));
constexpr int g() { Q1 q; return q.n.v + q.m; }
static_assert(g() == 62);
