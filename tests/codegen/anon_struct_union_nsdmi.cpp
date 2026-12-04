// [class.base.init]/9, [class.default.ctor]/3 (P3074R7), the anonymous-struct
// extension (WP-4327): a union's default constructor initializes the members of
// an anonymous struct member from their default member initializers at
// -std=c++26 too. P3074 makes a variant member's non-trivial default
// constructor leave the union's trivial, but an anonymous struct whose members
// have default member initializers keeps the union's non-trivial, as before
// C++26. Namespace scope, class scope, nested anonymous members, a member
// without an initializer, an anonymous struct after a plain variant member,
// a template, and default, value and aggregate initialization.
union U { struct { float x = 1, y = 2; }; float v[2]; };
struct C { union { struct { float x = 3, y = 4; }; float v[2]; }; int k = 9; };
union N { struct { union { struct { int a = 11; int b = 12; }; long l; }; int c = 13; }; char z; };
union M { struct { int p = 31; int u; int r = 33; }; int w[3]; };
union L { int first; struct { int s = 41; short t = 42; }; };
struct NT { int v; NT() : v(61) {} };
union T { struct { NT n; int m = 62; }; int i; };
template <class X> union TU { struct { X x = X(1); }; X y; };
// No default member initializer: the union stays trivial.
union W { struct { int b; }; int a; };

U ug;
C cg;
TU<long> tg;

float use_u() { U u; U a{}; U b = U(); return u.x + u.y + a.x + b.y; }
float use_c() { C c; C d{}; return c.x + c.y + d.x + float(d.k); }
int use_n() { N n; return n.a + n.b + n.c; }
int use_m() { M m; L l; return m.p + m.r + l.s + l.t; }
int use_t() { T t; TU<int> tu; W w; w.b = 1; return t.n.v + t.m + tu.x + w.b; }
U *heap_u() { return new U; }
