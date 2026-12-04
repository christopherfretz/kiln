// [class.base.init]/9, [class.default.ctor]/3 as P3074R7 changes it, and the
// anonymous-struct extension (clang, GCC): a union's default constructor
// initializes the members of an anonymous struct member from their default
// member initializers. P3074 (C++26) lets a variant member's non-trivial
// default constructor leave its union's trivial; an anonymous struct whose
// members have default member initializers still makes it non-trivial, so
// they are initialized as before C++26 (WP-4327; the C++20 run is
// anonymous-struct-default-member-init-run.cpp). Unions at namespace and class
// scope, nested anonymous members, a member without an initializer, a plain
// variant member before the anonymous struct or with the initializer itself,
// named struct members, static, automatic, dynamic and placement storage, and
// default, value and aggregate initialization.
//@ std: c++26
//@ expect: run
//@ stdout: 1 2 3 4 9
//@ stdout: 11 12 13
//@ stdout: 21 22
//@ stdout: 31 33
//@ stdout: 41 42
//@ stdout: 51 52 51 52
//@ stdout: 61 62
//@ stdout: 71 1 2 3 4
//@ stdout: 1 2 1 2 1 2
//@ stdout: 1 2
//@ stdout: 1 2 1 2 5 6
//@ stdout: 7 8
//@ stdout: 3 4 11 12 13 31 33 41 42
//@ stdout: 7 8 9 1 7
//@ stdout: 5 7
extern "C" int printf(const char *, ...);
#include <new>

union U { struct { float x = 1, y = 2; }; float v[2]; };
struct C { union { struct { float x = 3, y = 4; }; float v[2]; }; int k = 9; };
union N { struct { union { struct { int a = 11; int b = 12; }; long l; }; int c = 13; }; char z; };
struct NC { union { union { struct { int a = 21, b = 22; }; int q; }; double d; }; };
union M { struct { int p = 31; int u; int r = 33; }; int w[3]; };
union L { int first; struct { int s = 41; short t = 42; }; };
struct P { int x = 51, y = 52; };
union NU { P p; int i; };
union NU2 { int i; P p = P{}; };
struct NT { int v; NT() : v(61) {} };
union T { struct { NT n; int m = 62; }; int i; };
union G { struct { int g1 = 71; }; int g2; };
union V { int a = 7; struct { int b; float c; }; };
union V2 { struct { int b; NT n; }; int a = 8; };
struct H { union { int a = 9; struct { int b; NT n; }; }; int z = 1; };
template <class X> union TU { struct { X x = X(5); }; X y; };
struct TC { union { struct { short s = 7; }; int i; }; };
G gglob;
U uglob;
C cglob;

int main() {
  U u; C c; N n; NC nc; M m; L l; NU2 nu2; T t; NU nu{};
  printf("%g %g %g %g %d\n", u.x, u.y, c.x, c.y, c.k);
  printf("%d %d %d\n", n.a, n.b, n.c);
  printf("%d %d\n", nc.a, nc.b);
  printf("%d %d\n", m.p, m.r);
  printf("%d %d\n", l.s, l.t);
  printf("%d %d %d %d\n", nu2.p.x, nu2.p.y, nu.p.x, nu.p.y);
  printf("%d %d\n", t.n.v, t.m);
  printf("%d %g %g %g %g\n", gglob.g1, uglob.x, uglob.y, cglob.x, cglob.y);
  U *hp = new U; U *hv = new U(); U *hb = new U{};
  printf("%g %g %g %g %g %g\n", hp->x, hp->y, hv->x, hv->y, hb->x, hb->y);
  delete hp; delete hv; delete hb;
  alignas(U) unsigned char buf[sizeof(U)];
  U *pp = ::new (buf) U;
  printf("%g %g\n", pp->x, pp->y);
  U a{}, b = U(), d{.v = {5, 6}};
  printf("%g %g %g %g %g %g\n", a.x, a.y, b.x, b.y, d.v[0], d.v[1]);
  U e{{7, 8}};
  printf("%g %g\n", e.x, e.y);
  C cc{}; N nn{}; M mm{}; L ll{};
  printf("%g %g %d %d %d %d %d %d %d\n", cc.x, cc.y, nn.a, nn.b, nn.c, mm.p, mm.r, ll.s, ll.t);
  V v; V2 v2; H h; V vb{};
  printf("%d %d %d %d %d\n", v.a, v2.a, h.a, h.z, vb.a);
  TU<int> tu; TC tc;
  printf("%d %d\n", tu.x, tc.s);
}
