// [dcl.link]/6: the extern "C" declarations of one name declare one function or
// variable, whatever namespace each is in. A block-scope declaration in a
// namespace that has such a declaration redeclares it ([dcl.meaning.general]
// /3.5) also when the entity was first declared in a block of another
// namespace. Each name here is defined with C language linkage only, so a
// block-scope declaration of another entity does not link. WP-6270.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 4 5 6 / 11 12 13 / 21 22 23 24 / 31 32 33 34 35 36 / 41 42 / 51
extern "C" int printf(const char *, ...);

// The first block is in the global namespace: a function, then a variable.
extern "C" void f0() { int c1(int), c2(int), c3(int), c4(int); extern int v1, v2; }
namespace a {
extern "C" int c1(int), c2(int), c3(int), c4(int), v1, v2;
int fn() { int c1(int); return c1(0); }
struct S { int m() { int c2(int); return c2(0); } };
int lam() { return [] { int c3(int); return c3(0); }(); }
template <class T> int tm(T) { int c4(int); return c4(0); }
int var() { extern int v1; return v1; }
template <class T> int tv(T) { extern int v2; return v2; }
}

extern "C" { int c1(int) { return 1; } int c2(int) { return 2; } int c3(int) { return 3; } int c4(int) { return 4; } }
int v1 = 5, v2 = 6;

// A variable of an inline function, all in linkage specifications.
extern "C" { inline int f1() { extern int x1; return x1; } }
namespace a { extern "C" { extern int x1; } int x() { extern int x1; return x1; } }
extern "C" { int x1 = 11; }
// The first block is in another namespace, which a linkage specification holds.
extern "C" { namespace b { void f2() { extern int x2; int x3(int); } } }
extern "C" int x2, x3(int);
int gx2() { extern int x2; return x2; }
int gx3() { int x3(int); return x3(0); }
int x2 = 12;
int x3(int) { return 13; }

// ... in a namespace of the namespace that is not inline, and in an inline
// namespace of another one.
namespace a { namespace n { extern "C" void f3() { int n1(int); extern int n2; } } }
namespace b { inline namespace i { extern "C" void f4() { int n3(int); extern int n4; } } }
namespace a {
extern "C" int n1(int), n2, n3(int), n4;
int nest(int k) { int n1(int); extern int n2; int n3(int); extern int n4; return k == 0 ? n1(0) : k == 1 ? n2 : k == 2 ? n3(0) : n4; }
}
extern "C" { int n1(int) { return 21; } int n2 = 22; int n3(int) { return 23; } int n4 = 24; }

// The first block is in an inline namespace of the namespace, one and two
// levels deep, and the namespace has a declaration of its own.
namespace w {
inline namespace i {
extern "C" void f5() { int w1(int); extern int w2; }
inline namespace j { extern "C" void f6() { int w3(int); extern int w4; } }
}
extern "C" int w1(int), w2, w3(int), w4;
int one() { int w1(int); return w1(0); }
int two() { extern int w2; return w2; }
int three() { int w3(int); return w3(0); }
int four() { extern int w4; return w4; }
}
namespace w { int five() { int w1(int); return w1(0) + 4; } int six() { int w3(int); return w3(0) + 3; } }
extern "C" { int w1(int) { return 31; } int w2 = 32; int w3(int) { return 33; } int w4 = 34; }

// The namespace itself is inline, and the first block stands in the enclosing
// one or in its sibling.
namespace o { extern "C" void f7() { int o1(int); } inline namespace i { extern "C" void f8() { extern int o2; } } }
namespace o { inline namespace j { extern "C" int o1(int), o2; int o1g() { int o1(int); return o1(0); } int o2g() { extern int o2; return o2; } } }
extern "C" { int o1(int) { return 41; } int o2 = 42; }

// Without the extern "C" declaration the block of an inline namespace declares
// another function (WP-5751).
namespace u { inline namespace i { void f9() { int u1(int); } } int u() { int u1(int); return u1(0); } int u1(int) { return 51; } }

int main() {
  printf("%d %d %d %d %d %d / ", a::fn(), a::S().m(), a::lam(), a::tm(0), a::var(), a::tv(0));
  printf("%d %d %d / ", a::x() * (f1() == 11), gx2(), gx3());
  printf("%d %d %d %d / ", a::nest(0), a::nest(1), a::nest(2), a::nest(3));
  printf("%d %d %d %d %d %d / ", w::one(), w::two(), w::three(), w::four(), w::five(), w::six());
  printf("%d %d / %d\n", o::o1g(), o::o2g(), u::u());
}
