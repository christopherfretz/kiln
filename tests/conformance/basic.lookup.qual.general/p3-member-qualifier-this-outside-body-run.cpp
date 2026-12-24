// [temp.dep.type]/1: `this` in a member or local class of a template is of the
// current instantiation, also outside a function body (a default member
// initializer, a trailing return type, an exception specification, a
// requires-clause, a lambda), and so is an object of the class in a friend. The
// first name of the qualifier, found at the definition, stands: clang 19 and 22
// and g++ 13, 14 and 16.1 all call `B1`'s functions (WP-5792).
// By the letter of [temp.dep.type]/5.4 the name would be dependent in a class with a
// dependent base: docs/status/deviations.md.
//@ expect: run
//@ std: c++20
//@ stdout: member class: 1 1 1 1 | member templates: 1 1 1 | local class: 1111
//@ stdout: friends: 1 1 1 1 1
extern "C" int printf(const char *, ...);
struct B1 { constexpr int m() const { return 1; } constexpr char g() const noexcept(true) { return 1;} };
struct B2 { constexpr int m() const { return 2; } constexpr int g() const noexcept(false) { return 1; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
template <class T> struct A {
  struct M : B1, B2, T {
    int v = this->N::B::m();
    auto t() -> decltype(this->N::B::g()) { return 1; }
    void n() noexcept(noexcept(this->N::B::g())) {}
    int la() { return [this] { return this->N::B::m(); }(); }
  };
  struct K : B1, B2, T {
    template <class U> int u(U) { return this->N::B::m(); }
    template <class U> auto w(U) -> decltype(this->N::B::g()) { return 1; }
    template <class U> int x(U) requires (noexcept(this->N::B::g())) { return 1; }
    template <class U> int x(U) { return 2; }
  };
};
template <class T> int loc() {
  struct M : B1, B2, T {
    int v = this->N::B::m();
    auto t() -> decltype(this->N::B::g()) { return 1; }
    void n() noexcept(noexcept(this->N::B::g())) {}
    int la() { return [this] { return this->N::B::m(); }(); }
  } m;
  return m.v * 1000 + sizeof(m.t()) * 100 + noexcept(m.n()) * 10 + m.la();
}
template <class T> struct C : B1, B2, T {
  friend int p(C &c) { return c.N::B::m(); }
  friend int pp(C *c) { return c->N::B::m(); }
};
template <class T> struct P {};
template <class T> struct P<T *> : B1, B2, T {
  friend int q(P &c) { return c.N::B::m(); }
  friend int ql(P &c) { return [&] { return c.N::B::m(); }(); }
};
template <class T> struct O {
  template <class U> struct I : B1, B2, U {
    friend int r(I &c) { return c.N::B::m(); }
  };
};
int main() {
  A<HN>::M m;
  A<HN>::K k;
  printf("member class: %d %d %d %d | member templates: %d %d %d | local class: %d\n", m.v, (int)sizeof(m.t()),
         noexcept(m.n()), m.la(), k.u(1), (int)sizeof(k.w(1)), k.x(1), loc<HN>());
  C<HN> c;
  P<HN *> q_;
  O<int>::I<HN> i;
  printf("friends: %d %d %d %d %d\n", p(c), pp(&c), q(q_), ql(q_), r(i));
}
