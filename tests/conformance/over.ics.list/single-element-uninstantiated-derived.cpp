// [over.ics.list]/3, [temp.inst]/2: a list holding one element of a class
// derived from the parameter's class converts as that element. Whether the
// element's class is derived depends on its completeness, so a class
// template specialization not instantiated yet is instantiated then, and
// the answer does not depend on an earlier instantiation: `D<long>` is
// first instantiated by the conversion, `D<int>` beforehand (WP-5056).
// The element is an lvalue, a reference, a call, a member, or an operand
// of decltype. Matches clang 19 and 22.
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};
char take(Meta);
int take(...);
char takeref(const Meta &);
int takeref(...);

// Not instantiated before the conversion.
extern D<long> x;
static_assert(sizeof(take({x})) == 1, "");
void f() { take({x}); }

// Instantiated before: the same answers.
using force = decltype(sizeof(D<int>));
extern D<int> y;
static_assert(sizeof(take({y})) == 1, "");
void g() { take({y}); }

// Other element forms, each yielding a class not instantiated yet.
extern D<short> &r;
static_assert(sizeof(take({r})) == 1, "");
D<char> mk();
static_assert(sizeof(take({mk()})) == 1, "");
struct H { D<unsigned> &m; };
extern H h;
static_assert(sizeof(take({h.m})) == 1, "");
extern D<unsigned long> u;
using T = decltype(take({u}));
static_assert(sizeof(T) == 1, "");
extern D<long long> v;
static_assert(sizeof(takeref({v})) == 1, "");
