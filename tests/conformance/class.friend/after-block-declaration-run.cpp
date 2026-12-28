// [basic.link]/8, [class.friend]/4: a friend declaration redeclares the
// function an earlier block-scope declaration declared, so a call through the
// friend uses what that declaration said (here its assembler name), and a
// qualified friend finds it. WP-5751.
//@ expect: run
//@ stdout: 1 2 3 4 5 6
#include <cstdio>
struct A {};
extern "C" {
int l_plain(A) { return 1; }
int l_inst(A) { return 2; }
int l_qual(A) { return 3; }
int l_member(A) { return 4; }
int l_early(A) { return 5; }
}
void f() {
  int plain(A) __asm__("l_plain");
  int inst(A) __asm__("l_inst");
}
namespace n {
struct B : A {};
void f() { int qual(A) __asm__("l_qual"); }
struct M { void f() { int member(B) __asm__("l_member"); } };
template <class T> auto t() { int early(T) __asm__("l_early"); return 1; }
int once = t<B>();
struct D;
void g() { int defined(D *); }
struct D { friend int defined(D *) { return 6; } };
}
struct S : A { friend int plain(A); };
template <class T> struct R : A { friend int inst(A); };
struct Q : n::B { friend int n::qual(A); friend int ::plain(A); };
namespace n { struct C : B { friend int member(B); friend int early(B); friend int qual(A); }; }
int main() {
  std::printf("%d %d %d %d %d %d\n", plain(S()), inst(R<int>()), qual(n::C()), member(n::C()), early(n::C()),
              defined((n::D *)nullptr));
}
