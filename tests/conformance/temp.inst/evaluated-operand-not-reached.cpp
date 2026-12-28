// [basic.def.odr], [temp.inst]/5, /8: a function or variable that is not
// constexpr is odr-used by an expression that is evaluated, although the
// second operand of `||` is not reached: its definition is instantiated.
// GCC 13, 14 and 16.1 agree (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 39:23 note "in instantiation of function template specialization 'f<int, 1>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 40:23 note "in instantiation of variable template specialization 'v<int, 1>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 41:22 note "in instantiation of function template specialization 'f<int, 2>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 41:55 note "in instantiation of variable template specialization 'v<int, 2>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 42:24 note "in instantiation of function template specialization 'f<int, 3>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 43:24 note "in instantiation of variable template specialization 'v<int, 3>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 44:41 note "in instantiation of function template specialization 'f<int, 4>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 45:41 note "in instantiation of variable template specialization 'v<int, 4>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 46:19 note "in instantiation of function template specialization 'f<int, 5>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 47:19 note "in instantiation of variable template specialization 'v<int, 5>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 49:38 note "in instantiation of function template specialization 'f<int, 6>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 50:38 note "in instantiation of variable template specialization 'v<int, 6>' requested here"
//@ diag: 36:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 52:25 note "in instantiation of function template specialization 'f<int, 7>' requested here"
//@ diag: 37:35 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 53:25 note "in instantiation of variable template specialization 'v<int, 7>' requested here"
template <class T, int N> int f() { return T::none; }
template <class T, int N> int v = T::none;

static_assert(true || f<int, 1>() == 1);
static_assert(true || v<int, 1> == 1);
enum { e1 = (true || f<int, 2>() == 1), e2 = (true || v<int, 2> == 1) };
extern int a1[(true || f<int, 3>() == 1) ? 1 : -1];
extern int a2[(true || v<int, 3> == 1) ? 1 : -1];
constexpr auto n1 = sizeof(int[(true || f<int, 4>() == 1) ? 1 : -1]);
constexpr auto n2 = sizeof(int[(true || v<int, 4> == 1) ? 1 : -1]);
bool b1 = true || f<int, 5>() == 1;
bool b2 = true || v<int, 5> == 1;
void g() {
  (void)sizeof([] { bool n = true || f<int, 6>() == 1; return n; }());
  (void)sizeof([] { bool n = true || v<int, 6> == 1; return n; }());
}
int h1(bool x = true || f<int, 7>() == 1);
int h2(bool x = true || v<int, 7> == 1);
int y1 = sizeof(h1());
int y2 = sizeof(h2());
