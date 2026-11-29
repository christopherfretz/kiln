// [class.friend]/4, [class.friend]/7: a failed qualified friend declaration
// is not entered into the qualified class or namespace's lookup table, so
// subsequent lookups still report the missing member and valid explicit
// specializations of existing members are unaffected.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 18:26 error "friend declaration of 'nope' does not match any declaration in 'S'"
//@ diag: 19:25 error "no member named 'nope' in 'S'"
//@ diag: 22:26 error "friend declaration of 'nope' does not match any declaration in namespace 'N'"
//@ diag: 23:24 error "no member named 'nope' in namespace 'N'"
//@ diag: 26:46 error "friend declaration of 'nope' does not match any declaration in namespace 'M'"
//@ diag: 27:18 error "no member named 'nope' in namespace 'M'"
//@ diag: 34:34 error "friend declaration of 'f' does not match any declaration in 'P::A<int>'"
//@ diag: 31:7 note "candidate function has different number of parameters (expected 1 but has 0)"

struct S {};
struct G { friend int S::nope(); };
int use1() { return S().nope(); }

namespace N { int f(); }
struct H { friend int N::nope(); };
int use2() { return N::nope(); }

namespace M { template <class T> void g(T); }
struct K { template <class T> friend void M::nope(T); };
void use3() { M::nope(1); }

namespace P {
template <class T> struct A {
  int f();
};
} // namespace P
struct L { friend int P::A<int>::f(int); };
template <> int P::A<int>::f() { return 1; }
