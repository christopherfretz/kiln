// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.2, /5.4: the first name of a
// member access's qualifier is looked up in the object's class. It is dependent, and
// the class of the instantiation decides, if that class is not the current
// instantiation, or is (a local class in its function, /1.5) and has a dependent base
// and no such name (WP-5792).
// The access in a `decltype`, `noexcept`, `sizeof`, `static_assert`, trailing
// return type, constraint and in deduction. clang 19 and 22 agree on every value.
// g++ 13, 14 and 16.1 give 1 where the definition's `B` has the member, and
// reject `static_assertion`, `sfinae`, `requires_clause` and `requires_expr`, and
// so did kiln.
//@ expect: run
//@ stdout: sizeof_call=2 decltype_type=2 static_assertion=2 noexcept_operator=2 argument_type=2 deduced_type=2 trailing_return=2 sfinae=2 requires_clause=21 requires_expr=2
extern "C" int printf(const char *, ...);

struct B1 {
  int m() { return 1; }
  static int s() { return 1; }
  int d = 1;
  template <int I> int f() { return 1; }
  operator int() { return 1; }
  enum { e = 1 };
  char (&r())[1];
};
struct B2 {
  int m() { return 2; }
  static int s() { return 2; }
  int d = 2;
  template <int I> int f() { return 2; }
  operator int() { return 2; }
  enum { e = 2 };
  char (&r())[2];
  int only() { return 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; using Only = B2; }; };
struct X : B1, B2, HN {};

namespace sizeof_call {
template <class T> int g(T t) { struct L : T {} l; return sizeof(l.N::B::r()); }
int run() { return g(X{}); }
}  // namespace sizeof_call

namespace decltype_type {
template <class T> int g(T t) { struct L : T {} l; return sizeof(decltype(l.N::B::r())); }
int run() { return g(X{}); }
}  // namespace decltype_type

namespace static_assertion {
  template <class T> int g(T t) { struct L : T {} l; static_assert(sizeof(l.N::B::r()) == 2);
      char a[sizeof(l.N::B::r())]; return sizeof a; }
int run() { return g(X{}); }
}  // namespace static_assertion

namespace noexcept_operator {
  struct C1 { int m() noexcept; }; struct C2 { int m(); }; namespace O { using B = C1; }
      struct Y : C1, C2 { struct O { using B = C2; }; };
template <class T> int g(T t) { struct L : T {} l; return noexcept(l.O::B::m()) ? 1 : 2; }
int run() { return g(Y{}); }
}  // namespace noexcept_operator

namespace argument_type {
  struct C1 { char m() { return 0; } }; struct C2 { long m() { return 0; } }; namespace O {
      using B = C1; } struct Y : C1, C2 { struct O { using B = C2; }; }; int pick(char) { return 1;
      } int pick(long) { return 2; }
template <class T> int g(T t) { struct L : T {} l; return pick(l.O::B::m()); }
int run() { return g(Y{}); }
}  // namespace argument_type

namespace deduced_type {
  struct C1 { char m() { return 0; } }; struct C2 { short m() { return 0; } }; namespace O {
      using B = C1; } struct Y : C1, C2 { struct O { using B = C2; }; };
template <class T> int g(T t) { struct L : T {} l; auto v = l.O::B::m(); return sizeof v; }
int run() { return g(Y{}); }
}  // namespace deduced_type

namespace trailing_return {
  template <class T> struct A { struct M : T {}; static M mk();
      auto g(M &x) -> char (*)[sizeof(x.N::B::r())]; };
int run() { return sizeof(*(decltype(A<X>{}.g(*(A<X>::M *)0)))0); }
}  // namespace trailing_return

namespace sfinae {
  template <class T> struct A { struct M : T {};
      template <class U> static auto t(U *, M *x) -> decltype(x->N::Only::m()) { return 2; }
      static int t(...) { return 1; } };
int run() { static X b; return A<X>::t((int *)0, (A<X>::M *)(void *)&b); }
}  // namespace sfinae

namespace requires_clause {
  template <class T> struct A { struct M : T {};
      template <class U> static int t(U, M *x) requires requires { x->N::Only::m(); } { return 2; }
      static int t(...) { return 1; } };
struct Y : B1, B2 {};
int run() { return A<X>::t(0, 0) * 10 + A<Y>::t(0, 0); }
}  // namespace requires_clause

namespace requires_expr {
  template <class T> int g(T t) { struct L : T {} l; if constexpr (requires { l.N::Only::m();
      }) return 2; else return 1; }
int run() { return g(X{}); }
}  // namespace requires_expr

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(sizeof_call);
  SHOW(decltype_type);
  SHOW(static_assertion);
  SHOW(noexcept_operator);
  SHOW(argument_type);
  SHOW(deduced_type);
  SHOW(trailing_return);
  SHOW(sfinae);
  SHOW(requires_clause);
  SHOW(requires_expr);
  printf("\n");
}
