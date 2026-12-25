// [expr.new]/23, [dcl.init.aggr]/5, spec/ast.md §5.8 "Position" (WP-6073):
// a use leaves out elements of the list, and their class has no default
// constructor. The use is refused though it reads only an element that the
// list gives a value, also in the initializer of a constant variable and in
// an unevaluated operand. GCC 16.1 accepts all of these
// (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 24:54 error "no matching constructor for initialization of 'Call'"
//@ diag: 25:66 error "no matching constructor for initialization of 'Variable'"
//@ diag: 26:54 error "no matching constructor for initialization of 'Size'"
//@ diag: 27:54 error "no matching constructor for initialization of 'Type'"
//@ diag: 28:60 error "no matching constructor for initialization of 'Global'"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct Call { int v; constexpr Call(int a) : v(a) {} };
struct Variable { int v; constexpr Variable(int a) : v(a) {} };
struct Size { int v; constexpr Size(int a) : v(a) {} };
struct Type { int v; constexpr Type(int a) : v(a) {} };
struct Global { int v; constexpr Global(int a) : v(a) {} };
struct Unused { int v; constexpr Unused(int a) : v(a) {} };
#define BOUND line() < 1000 ? 2 : 4
#define FIRST { int r = p[0].v; delete[] p; return r; }
constexpr int unused(Unused *p = new Unused[BOUND]{{1}, {2}}) FIRST
constexpr int call(Call *p = new Call[BOUND]{{1}, {2}}) FIRST
constexpr int variable(Variable *p = new Variable[BOUND]{{1}, {2}}) FIRST
constexpr int size(Size *p = new Size[BOUND]{{1}, {2}}) FIRST
constexpr int type(Type *p = new Type[BOUND]{{1}, {2}}) FIRST
constexpr int global(Global *p = new Global[BOUND]{{1}, {2}}) FIRST
static_assert(unused() == 1);
#line 1500
int f() { return call(); }
int g() { constexpr int v = variable(); return v; }
int h() { return sizeof(size()); }
decltype(type()) t;
int v = global();
