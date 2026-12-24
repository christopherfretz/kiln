// [dcl.link]/6, [dcl.meaning.general]/3.5: after a plain function has declared
// the namespace's own variable at block scope, a block-scope declaration in a
// template still redeclares the inline namespace's extern "C" one, as it does for
// a function (docs/status/deviations.md). WP-6270.
//@ skip(clang): there clang finds the namespace's own variable
//@ expect: run
//@ strict-diags
//@ stdout: 2 1
//@ stdout: 2 1
//@ stdout: 2 1
//@ stdout: 2 1
//@ stdout: 2 1 2
//@ stdout: 1 2 1
namespace a0 {
inline namespace i { extern "C" void f0() { extern int v0; } extern "C" int v0; }
int g1() { extern int v0; return v0; }
template <class T> int k1(T) { extern int v0; return v0; } template int k1(int);
int v0 = 2;
}
extern "C" { int v0 = 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { extern int v1; } extern "C" int v1; }
int g1() { extern int v1; return v1; }
struct M1 { template <class T> int m(T) { extern int v1; return v1; } }; template int M1::m(int); int mm1() { return M1().m(0); }
int v1 = 2;
}
extern "C" { int v1 = 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { extern int v2; } extern "C" int v2; }
int g1() { extern int v2; return v2; }
int l1() { return [](auto) { extern int v2; return v2; }(0); }
int v2 = 2;
}
extern "C" { int v2 = 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { extern int v3; } extern "C" int v3; }
int g1() { extern int v3; return v3; }
template <class T> struct C1 { int f() { extern int v3; return v3; } }; template struct C1<int>;
int v3 = 2;
}
extern "C" { int v3 = 1; }

namespace a4 {
inline namespace i { extern "C" void f4() { extern int v4; } extern "C" int v4; }
int g1() { extern int v4; return v4; }
template <class T> int k1(T) { extern int v4; return v4; } template int k1(int);
int g2() { extern int v4; return v4; }
int v4 = 2;
}
extern "C" { int v4 = 1; }

namespace a5 {
inline namespace i { extern "C" void f5() { extern int v5; } extern "C" int v5; }
template <class T> int k1(T) { extern int v5; return v5; } template int k1(int);
int g1() { extern int v5; return v5; }
template <class T> int k2(T) { extern int v5; return v5; } template int k2(int);
int v5 = 2;
}
extern "C" { int v5 = 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d\n", a0::g1(), a0::k1(0));
  printf("%d %d\n", a1::g1(), a1::mm1());
  printf("%d %d\n", a2::g1(), a2::l1());
  printf("%d %d\n", a3::g1(), a3::C1<int>().f());
  printf("%d %d %d\n", a4::g1(), a4::k1(0), a4::g2());
  printf("%d %d %d\n", a5::k1(0), a5::g1(), a5::k2(0));
}
