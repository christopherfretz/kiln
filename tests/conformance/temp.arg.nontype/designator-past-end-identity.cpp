// [temp.type]/2.4: two pointer template arguments are the same only when
// they designate the same object, and a pointer one past the end of an
// object ([basic.compound]/3) designates that object's end, not the
// object that may follow it: `&s.a + 1` is not `&s.b`, and `&t.u.a + 1`
// is not `&t.u.b + 1` (one past two different union members). A virtual
// base subobject, an empty base and a `[[no_unique_address]]` member are
// each their own object. The identity does not depend on how the
// argument was spelled. Explicit instantiations of the distinct
// arguments are distinct (kiln rejected `ei<&t.u.b + 1>` as a duplicate
// of `ei<&t.c>` before WP-3869). Reduced from downstream code.
//@ expect: compile-ok
//@ std: c++26
template <auto V> struct A {};
template <auto V> int ei() { return 0; }
constexpr int *next(int *p) { return p + 1; }

struct T { union { int a; int b; } u; int c; } t;
static_assert(!__is_same(A<&t.u.a + 1>, A<&t.u.b + 1>));
static_assert(!__is_same(A<&t.u.a + 1>, A<&t.c>));
static_assert(!__is_same(A<&t.u.b + 1>, A<&t.c>));
static_assert(__is_same(A<&t.u.b + 1>, A<next(&t.u.b)>));
static_assert(__is_same(A<&t.u.a + 1>, A<next(&t.u.a)>));
static_assert(&t.u.a + 1 == &t.c);
template int ei<&t.u.a + 1>();
template int ei<&t.u.b + 1>();
template int ei<&t.c>();

union UA { int a[2]; int b[2]; } ua;
static_assert(!__is_same(A<ua.a + 2>, A<ua.b + 2>));
static_assert(__is_same(A<ua.a + 2>, A<&ua.a[1] + 1>));
static_assert(__is_same(A<ua.b + 2>, A<next(&ua.b[1])>));
template int ei<ua.a + 2>();
template int ei<ua.b + 2>();

struct P2 { int a; int b; } s;
static_assert(!__is_same(A<&s.a + 1>, A<&s.b>));
static_assert(__is_same(A<&s.a + 1>, A<next(&s.a)>));
template int ei<&s.a + 1>();
template int ei<&s.b>();

int m[2][2];
static_assert(!__is_same(A<m[0] + 2>, A<&m[1][0]>));
static_assert(__is_same(A<m[0] + 2>, A<&m[0][1] + 1>));
static_assert(__is_same(A<m[1] + 2>, A<next(&m[1][1])>));

struct B { int x; };
struct D : B { int y; } d;
static_assert(!__is_same(A<static_cast<B *>(&d) + 1>, A<&d.x + 1>));
static_assert(!__is_same(A<&d.x + 1>, A<&d.y>));
static_assert(__is_same(A<&d.x>, A<&static_cast<B *>(&d)->x>));

struct VB { int v; };
struct M1 : virtual VB { int m1; };
struct M2 : virtual VB { int m2; };
struct VD : M1, M2 { int z; } vd;
static_assert(!__is_same(A<static_cast<const void *>(static_cast<VB *>(&vd))>,
                         A<static_cast<const void *>(&vd.v)>));
static_assert(__is_same(A<static_cast<VB *>(&vd)>,
                        A<static_cast<VB *>(static_cast<M2 *>(&vd))>));
template int ei<static_cast<const void *>(static_cast<VB *>(&vd))>();
template int ei<static_cast<const void *>(&vd.v)>();

struct E1 {};
struct E2 {};
struct EB : E1, E2 { int k; } eb;
static_assert(!__is_same(A<static_cast<const void *>(static_cast<E1 *>(&eb))>,
                         A<static_cast<const void *>(static_cast<E2 *>(&eb))>));
struct NU { [[no_unique_address]] E1 e; int k; } nu;
static_assert(!__is_same(A<static_cast<const void *>(&nu.e)>,
                         A<static_cast<const void *>(&nu.k)>));

struct A0 { int q; };
struct L0 : A0 { int l; };
struct R0 : A0 { int r; };
struct DD : L0, R0 { int w; } dd;
static_assert(!__is_same(A<static_cast<A0 *>(static_cast<L0 *>(&dd)) + 1>,
                         A<static_cast<const void *>(&dd.l)>));
static_assert(!__is_same(A<static_cast<A0 *>(static_cast<L0 *>(&dd))>,
                         A<static_cast<A0 *>(static_cast<R0 *>(&dd))>));
