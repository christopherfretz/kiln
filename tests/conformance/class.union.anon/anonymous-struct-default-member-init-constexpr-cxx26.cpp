// [class.default.ctor]/3 as P3074R7 changes it, [class.dtor]/7.2.2, and the
// anonymous-struct extension (clang, GCC): from C++26 a variant member's
// non-trivial default constructor no longer makes its union's non-trivial,
// but an anonymous struct whose members have default member initializers
// does: the union's default constructor initializes them, in constant
// evaluation too, and a non-trivial destructor of such a member deletes the
// union's (WP-4327). Unions at namespace and class scope, nested anonymous
// members, an anonymous struct after a plain variant member, a template, and
// constexpr and constinit variables. clang 22 agrees on all of these.
//@ std: c++26
//@ expect: compile-ok
//@ strict-diags
union U { struct { float x = 1, y = 2; }; float v[2]; };
static_assert(!__is_trivially_constructible(U));
static_assert(__is_trivially_destructible(U));
static_assert(__is_trivially_copyable(U));
static_assert(__is_aggregate(U));
constexpr U cu{};
static_assert(cu.x == 1 && cu.y == 2);
constexpr U cu2 = U();
static_assert(cu2.y == 2);
constinit U ci;
constexpr float fu() { U u; return u.x + u.y; }
static_assert(fu() == 3);
constexpr float fu2() { U u; u.v[0] = 5; return u.v[0]; }
static_assert(fu2() == 5);
constexpr float fu3() { U u{.v = {4, 5}}; return u.v[1]; }
static_assert(fu3() == 5);

struct C { union { struct { int x = 3, y = 4; }; int v[2]; }; constexpr C() {} };
constexpr C cc;
static_assert(cc.x == 3 && cc.y == 4);
struct C2 { union { struct { int x = 3, y = 4; }; int v[2]; }; };
static_assert(!__is_trivially_constructible(C2));
constexpr int fc() { C2 c; return c.x * 10 + c.y; }
static_assert(fc() == 34);
constinit C2 c2i;

union L { int first; struct { int s = 41; short t = 42; }; };
constexpr int fl() { L l; return l.s + l.t; }
static_assert(fl() == 83);
constexpr L cl{};
static_assert(cl.s == 41);

union N { struct { union { struct { int a = 11; int b = 12; }; long l; }; int c = 13; }; char z; };
constexpr int fn() { N n; return n.a + n.b + n.c; }
static_assert(fn() == 36);
static_assert(!__is_trivially_constructible(N));
struct NC { union { union { struct { int a = 21, b = 22; }; int q; }; double d; }; };
constexpr int fnc() { NC n; return n.a + n.b; }
static_assert(fnc() == 43);
static_assert(!__is_trivially_constructible(NC));

template <class T> union TU { struct { T x = T(1); }; T y; };
constexpr int ft() { TU<int> t; return t.x; }
static_assert(ft() == 1);
static_assert(!__is_trivially_constructible(TU<int>));

// A member of the anonymous struct without an initializer is
// default-initialized with it.
struct NT { int v; constexpr NT() : v(61) {} };
union T1 { struct { NT n; int m = 62; }; int i; };
constexpr int ft1() { T1 t; return t.n.v + t.m; }
static_assert(ft1() == 123);

// [class.dtor]/7.2.2: the initialized member's non-trivial destructor
// deletes the union's.
struct S { int *p; constexpr S(int v) : p(new int(v)) {} constexpr ~S() { delete p; } };
union D1 { struct { S s = S(1); }; int i; };
static_assert(!__is_destructible(D1));
struct D2 { union { struct { S s = S(1); int k = 2; }; int i; }; };
static_assert(!__is_destructible(D2));

// Without default member initializers the union stays trivial.
union W { int a; struct { int b; }; };
static_assert(__is_trivially_constructible(W));
