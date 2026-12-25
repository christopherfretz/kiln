// [temp.inst]/5, /8, docs/status/deviations.md (WP-6073): the lists have a
// value for each element at each use, but leave elements out where the
// initializer is written (`Written`, `written`) or where another default
// argument or member initializer uses it (`outer`, `Outer`). A constant of
// the initializer could need them there, so a constexpr default constructor
// is instantiated. clang 22 accepts only `outer`, clang 19 `outer` and
// `Outer`; GCC accepts these two.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang accepts `outer`
//@ diag: 19:44 error "static assertion failed due to requirement '0 < 0'"
//@ diag: 19:44 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 19:44 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 19:44 error "static assertion failed due to requirement '3 < 0'"
constexpr int line(int l = __builtin_LINE()) { return l; }
template <int N> struct Never {
  int v;
  // No element needs this one:
  constexpr Never() : v(5) { static_assert(N < 0); }
  constexpr Never(int x) : v(x) {}
};
#define NEW(N, FEWER, MORE) new Never<N>[line() < 100 ? FEWER : MORE]{1, 2}
struct Written { Never<0> *p = NEW(0, 4, 2); };
int written(Never<1> *p = NEW(1, 4, 2)) { return p[1].v; }
int inner(Never<2> *p = NEW(2, 2, 4)) { return p[1].v; }
struct Inner { Never<3> *p = NEW(3, 2, 4); };
#line 200
int outer(int r = inner()) { return r; }
struct Outer { int r = Inner{}.p[1].v; };
int r = Written{}.p[1].v + written();
#line 50
int s = outer();
