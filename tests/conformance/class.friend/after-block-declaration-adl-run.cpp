// [basic.lookup.argdep]/4.2, [namespace.memdef]/3: argument-dependent lookup
// finds a qualified friend whose only earlier declaration is at block scope,
// as it finds an unqualified one. WP-5751.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 11 12 13 14 15 16 17 18 19 20
#include <cstdio>
namespace n {
struct A {};
void f() {
  int plain(A, int);
  int tmpl(A, int);
  int dep(A, int);
  int quiet(A, int) noexcept;
  int inl(A, int);
  constexpr int cexpr(A, int);
  int two(A, int);
  int operator+(A, int);
}
struct S : A {
  friend int n::plain(A, int);
  friend int n::quiet(A, int) noexcept;
  friend inline int n::inl(A, int);
  friend constexpr int n::cexpr(A, int);
  friend int n::operator+(A, int);
  friend int n::two(A, int);
};
struct Q : A { friend int n::two(A, int); };
template <class T> struct R : A { friend int n::tmpl(A, int); friend int n::dep(A, T); };
int g() { return plain(S(), 11); }
int h() { return tmpl(R<int>(), 12); }
int plain(A, int i) { return i; }
int tmpl(A, int i) { return i; }
int dep(A, int i) { return i; }
int quiet(A, int i) noexcept { return i; }
inline int inl(A, int i) { return i; }
constexpr int cexpr(A, int i) { return i; }
int two(A, int i) { return i; }
int operator+(A, int i) { return i; }
}
struct G {};
void f() { int glob(G, int); int globt(G, int); }
struct H : G { friend int ::glob(G, int); };
template <class T> struct J : G { friend int ::globt(G, int); };
int late() { return glob(H(), 18) + globt(J<int>(), 0); }
int glob(G, int i) { return i; }
int globt(G, int i) { return i; }
static_assert(noexcept(quiet(n::S(), 1)) && !noexcept(plain(n::S(), 1)));
int main() {
  std::printf("%d %d %d %d %d %d %d %d %d %d\n", n::g(), n::h(), dep(n::R<int>(), 13), quiet(n::S(), 14),
              inl(n::S(), 15), cexpr(n::S(), 16), two(n::Q(), 17), late(), n::S() + 19, two(n::S(), 20));
}
