// [class.friend]/1, [temp.friend]/1, [class.access]/6: a class befriends a
// function that is no template (WP-6009). In a template that looks like it (the
// same name, the same class or namespace, as many parameters, types that are
// equal or dependent) access is decided in each instantiation, as in clang, so
// the definitions below are accepted: none is instantiated, or only with the
// befriended specialization. Function qualifiers are not compared. The -errors
// and -mismatch siblings have the denied ones.
//@ std: c++20
//@ expect: compile-ok
// The implicit copy assignment operator, and a declared one.
struct A { template<class U> constexpr A& operator=(const U&) noexcept; };
class ZA { static constexpr int p = 5; friend constexpr A& A::operator=(const A&) noexcept; };
template<class U> constexpr A& A::operator=(const U&) noexcept { (void)ZA::p; return *this; }
struct B { template<class U> B& operator=(const U&) noexcept; B& operator=(const B&); };
class ZB { static constexpr int p = 5; friend B& B::operator=(const B&); };
template<class U> B& B::operator=(const U&) noexcept { (void)ZB::p; return *this; }
// Members: parameter forms, a dependent and a deduced return type.
struct F {
  template<class U> int f(U); int f(int);
  template<class U> int g(U*, int); int g(int, int);
  template<class... U> int h(U...); int h(int);
  template<int N> int i(int); int i(int);
  template<class U> U j(U); short j(int);
  template<class U> auto k(U); int k(int);
  template<class U> static int l(U); int l(int);
};
class ZF {
  static constexpr int p = 5;
  friend int F::f(int);
  friend int F::g(int, int);
  friend int F::h(int);
  friend int F::i(int);
  friend short F::j(int);
  friend int F::k(int);
  friend int F::l(int);
};
template<class U> int F::f(U) { return ZF::p; }
template<class U> int F::g(U*, int) { return ZF::p; }
template<class... U> int F::h(U...) { return ZF::p; }
template<int N> int F::i(int) { return ZF::p; }
template<class U> U F::j(U) { return ZF::p; }
template<class U> auto F::k(U) { return ZF::p; }
template<class U> int F::l(U) { return ZF::p; }
// Function qualifiers that differ, and a variadic pattern.
struct Q {
  template<class U> int f(U) const; int f(int);
  template<class U> int g(U) &; int g(int) &&;
  template<class U> int h(U) volatile; int h(int) const noexcept;
  template<class U> int i(U, ...); int i(int);
};
class ZQ {
  static constexpr int p = 5;
  friend int Q::f(int);
  friend int Q::g(int) &&;
  friend int Q::h(int) const noexcept;
  friend int Q::i(int);
};
template<class U> int Q::f(U) const { return ZQ::p; }
template<class U> int Q::g(U) & { return ZQ::p; }
template<class U> int Q::h(U) volatile { return ZQ::p; }
template<class U> int Q::i(U, ...) { return ZQ::p; }
// Constructors, free functions, functions of one namespace.
struct K { int x; template<class U> K(U); K(int); };
class ZK { static constexpr int p = 5; friend K::K(int); };
template<class U> K::K(U) : x(ZK::p) { (void)ZK::p; }
template<class U> int free1(U);
int free1(int);
namespace n { template<class U> int free2(const U&); int free2(const int&); }
class ZN { static constexpr int p = 5; friend int free1(int); friend int n::free2(const int&); };
template<class U> int free1(U) { return ZN::p; }
template<class U> int n::free2(const U&) { return ZN::p; }
// Members of a class template: any class may be the friend's.
template<class T> struct C { int f(T); int f2(int); template<class U> int m(U); };
struct D { int f(int); int f2(int); int m(int); };
class ZC { static constexpr int p = 5; friend int D::f(int); friend int D::f2(int); friend int D::m(int); };
template<class T> int C<T>::f(T) { return ZC::p; }
template<class T> int C<T>::f2(int) { return ZC::p; }
template<class T> template<class U> int C<T>::m(U) { return ZC::p; }
template<class T> struct E { int f(T); };
template<class T> struct G { int f(T); };
class ZE { static constexpr int p = 5; friend int G<int>::f(int); };
template<class T> int E<T>::f(T) { return ZE::p; }
template<class T> int G<T>::f(T) { return ZE::p; }
int g(G<int>& x) { return x.f(1); }
// Every kind of use, also in a lambda and in a local class.
struct M { template<class U> int f(U); int f(int); };
class ZM {
  ZM(int);
  ~ZM();
  int m;
  typedef int t;
  static constexpr int p = 5;
  friend int M::f(int);
};
template<class U> int M::f(U) {
  (void)ZM(1);
  ZM z(1);
  (void)new ZM(1);
  z.m = ZM::t(1);
  struct L { int f() { (void)ZM(1); return ZM::p; } };
  return L().f() + [] { return ZM::p; }() + [](auto x) { return x + ZM::p; }(1);
}
