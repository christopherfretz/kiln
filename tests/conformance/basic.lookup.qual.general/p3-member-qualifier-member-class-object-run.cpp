// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.2: the first name of a
// member access's qualifier is looked up in the object's class; with an object of
// dependent type that is not the current instantiation it is dependent, so the
// class of the instantiation decides (WP-5792).
// Objects of a member class of a class template ([temp.dep.type]/10.3 of the
// working draft, /7.3 of C++23: a dependent type), which an explicit
// specialization can replace. clang 19 and 22 agree on every value; g++ 13, 14
// and 16.1 keep what the definition found (1; `member_template` and
// `lambda_this` 11), and so did kiln.
//@ expect: run
//@ stdout: explicit_specialization=2 defined_later=2 out_of_line=2 dep_base=2 alias=2 friend_in_member_class=2 friend_in_outer_class=2 member_template=22 lambda_this=22 default_member_initializer=2 incomplete_pointer=2 incomplete_local_pointer=2 incomplete_reference=2 incomplete_specialization=2 unnamed_in_member_class=2 of_partial_specialization=2 of_member_template=2 array_of_T=2 array_of_class=2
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

namespace explicit_specialization {
template <class T> struct A { struct M : B1, B2 {}; int g() { M x; return x.N::B::m(); } };
template <> struct A<int>::M : X {};
int run() { return A<int>{}.g(); }
}  // namespace explicit_specialization

namespace defined_later {
template <class T> struct A { struct F; int g(F *x) { return x->N::B::m(); } };
template <class T> struct A<T>::F : X {};
int run() { A<int>::F f; return A<int>{}.g(&f); }
}  // namespace defined_later

namespace out_of_line {
template <class T> struct A { struct F; int g(F &x); };
template <class T> struct A<T>::F : T {};
template <class T> int A<T>::g(F &x) { return x.N::B::m(); }
int run() { A<X>::F f; return A<X>{}.g(f); }
}  // namespace out_of_line

namespace dep_base {
template <class T> struct A { struct F : T {}; int g(F &x) { return x.N::B::m(); } };
int run() { A<X>::F f; return A<X>{}.g(f); }
}  // namespace dep_base

namespace alias {
  template <class T> struct A { struct M : B1, B2 {}; using Q = M; int g() { Q x;
      return x.N::B::m(); } };
template <> struct A<int>::M : X {};
int run() { return A<int>{}.g(); }
}  // namespace alias

namespace friend_in_member_class {
template <class T> struct A { struct M : T { friend int fr(M &x) { return x.N::B::m(); } }; };
int run() { A<X>::M m; return fr(m); }
}  // namespace friend_in_member_class

namespace friend_in_outer_class {
  template <class T> struct A { struct M : T {}; friend int fr(A &, M &x) { return x.N::B::m(); } };
int run() { A<X> a; A<X>::M m; return fr(a, m); }
}  // namespace friend_in_outer_class

namespace member_template {
  template <class T> struct A { template <class U> struct M : U {}; int g() { M<X> x;
      return x.N::B::m(); } int h() { M<T> x; return x.N::B::m(); } };
int run() { return A<X>{}.g() * 10 + A<X>{}.h(); }
}  // namespace member_template

namespace lambda_this {
  template <class T> struct A { struct M : T {}; M x; int g() { return [this] { return x.N::B::m();
      }(); } int h() { return this->x.N::B::m(); } };
int run() { return A<X>{}.g() * 10 + A<X>{}.h(); }
}  // namespace lambda_this

namespace default_member_initializer {
template <class T> struct A { struct M : T {}; M x; int v = x.N::B::m(); };
int run() { return A<X>{}.v; }
}  // namespace default_member_initializer

// The access completes the class before the name is looked up.
namespace incomplete_pointer {
template <class T> struct A { struct M : T {}; static int g(M *p) { return p->N::B::m(); } };
int run() { static X b; return A<X>::g((A<X>::M *)(void *)&b); }
}  // namespace incomplete_pointer

namespace incomplete_local_pointer {
  template <class T> struct A { struct M : T {}; static int g() { static X b;
      M *q = (M *)(void *)&b; return q->N::B::m(); } };
int run() { return A<X>::g(); }
}  // namespace incomplete_local_pointer

namespace incomplete_reference {
  template <class T> struct A { struct M : T {}; static M &mk() { static X b;
      return *(M *)(void *)&b; } static int g() { return mk().N::B::m(); } };
int run() { return A<X>::g(); }
}  // namespace incomplete_reference

namespace incomplete_specialization {
template <class T> struct Z : X {};
template <class T> int g(T) { static X b; Z<T> *q = (Z<T> *)(void *)&b; return q->N::B::m(); }
int run() { return g(0); }
}  // namespace incomplete_specialization

namespace unnamed_in_member_class {
  template <class T> struct A { struct M { struct : B1, B2 {} u; }; int g(M &x) {
      return x.u.N::B::m(); } };
template <> struct A<int>::M { X u; };
int run() { A<int>::M m; return A<int>{}.g(m); }
}  // namespace unnamed_in_member_class

namespace of_partial_specialization {
  template <class T> struct A; template <class T> struct A<T *> { struct M : T {}; int g(M &x) {
      return x.N::B::m(); } };
int run() { A<X *>::M m; return A<X *>{}.g(m); }
}  // namespace of_partial_specialization

namespace of_member_template {
  template <class T> struct A { template <class U> struct W { struct M : U {}; int g(M &x) {
      return x.N::B::m(); } }; };
int run() { A<int>::W<X>::M m; return A<int>::W<X>{}.g(m); }
}  // namespace of_member_template

// clang and g++ differ here as for `T`; an array decays before `->`.
namespace array_of_T {
template <class T> int g(T) { T a[2]; return a->N::B::m(); }
int run() { return g(X{}); }
}  // namespace array_of_T

// No template: g++ gives 2 here, kiln gave 1.
namespace array_of_class {
int run() { X a[2]; return a->N::B::m(); }
}  // namespace array_of_class

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(explicit_specialization);
  SHOW(defined_later);
  SHOW(out_of_line);
  SHOW(dep_base);
  SHOW(alias);
  SHOW(friend_in_member_class);
  SHOW(friend_in_outer_class);
  SHOW(member_template);
  SHOW(lambda_this);
  SHOW(default_member_initializer);
  SHOW(incomplete_pointer);
  SHOW(incomplete_local_pointer);
  SHOW(incomplete_reference);
  SHOW(incomplete_specialization);
  SHOW(unnamed_in_member_class);
  SHOW(of_partial_specialization);
  SHOW(of_member_template);
  SHOW(array_of_T);
  SHOW(array_of_class);
  printf("\n");
}
