// [expr.new]/23, [dcl.init.aggr]/5, spec/ast.md §5.8 "Position" (WP-6073):
// as use-array-new-unread-refused.cpp, in constant expressions: the use
// leaves out elements that have no initializer, so it is refused though the
// constant reads only an element that the list gives a value. GCC 16.1
// accepts all of these (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 21:59 error "no matching constructor for initialization of 'Assert'"
//@ diag: 22:60 error "no matching constructor for initialization of 'Number'"
//@ diag: 23:63 error "no matching constructor for initialization of 'Argument'"
//@ diag: 24:54 error "no matching constructor for initialization of 'Size'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Assert { int v; constexpr Assert(int a) : v(a) {} };
struct Number { int v; constexpr Number(int a) : v(a) {} };
struct Argument { int v; constexpr Argument(int a) : v(a) {} };
struct Size { int v; constexpr Size(int a) : v(a) {} };
#define BOUND line() < 1000 ? 2 : 4
#define FIRST { int r = p[0].v; delete[] p; return r; }
template <int I> struct Value { static constexpr int v = I; };
constexpr int check(Assert *p = new Assert[BOUND]{{1}, {2}}) FIRST
constexpr int number(Number *p = new Number[BOUND]{{1}, {2}}) FIRST
constexpr int value(Argument *p = new Argument[BOUND]{{1}, {2}}) FIRST
constexpr int size(Size *p = new Size[BOUND]{{1}, {2}}) FIRST
#line 1500
static_assert(check() == 1);
enum { N = number() };
int f() { return Value<value()>::v; }
int g[size()];
