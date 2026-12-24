// [temp.dep.type]/1, [expr.ref]/2: `c->N::B::m()` on an array `c` is `(*c).N::B::m()`,
// and `*c` is of the current instantiation when the element is, so the definition's
// `N` stands as in p3-member-qualifier-own-class-run.cpp. g++ 13 and 14 answer 1 in all
// three (WP-5792).
//@ skip(clang): clang 19 and 22 look `N` up again for the array (2), not for `c[0]` (1)
//@ expect: run
//@ stdout: own 1, written 1, member class 2
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 1; } };
struct B2 { int m() { return 2; } };
namespace N { using B = B1; }
struct HN { struct N { using B = B2; }; };
struct X : B1, B2, HN {};
template <class T> struct C : T {
  struct M : T {};
  int own() { C c[2]; return c->N::B::m(); }
  int written() { C<T> c[2]; return c->N::B::m(); }
  int member_class() { M c[2]; return c->N::B::m(); }
};
int main() {
  C<X> c;
  printf("own %d, written %d, member class %d\n", c.own(), c.written(), c.member_class());
}
