// [dcl.link]/6, [dcl.meaning.general]/3.5: a block-scope variable declaration in
// a template of a namespace whose inline namespace declares the extern "C"
// variable redeclares that one; a later one in a plain function declares the
// namespace's own, which the namespace then defines. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 1 2
namespace a0 {
inline namespace i { extern "C" void f0() { extern int v0; } extern "C" int v0; }
template <class T> int k1(T) { extern int v0; return v0; } template int k1(int);
int g1() { extern int v0; return v0; }
int v0 = 2;
}
extern "C" { int v0 = 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { extern int v1; } extern "C" int v1; }
struct M1 { template <class T> int m(T) { extern int v1; return v1; } }; template int M1::m(int); int mm1() { return M1().m(0); }
int g1() { extern int v1; return v1; }
int v1 = 2;
}
extern "C" { int v1 = 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { extern int v2; } extern "C" int v2; }
int l1() { return [](auto) { extern int v2; return v2; }(0); }
int g1() { extern int v2; return v2; }
int v2 = 2;
}
extern "C" { int v2 = 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { extern int v3; } extern "C" int v3; }
template <class T> struct C1 { int f() { extern int v3; return v3; } }; template struct C1<int>;
int g1() { extern int v3; return v3; }
int v3 = 2;
}
extern "C" { int v3 = 1; }

namespace a4 {
inline namespace i { extern "C" void f4() { extern int v4; } extern "C" int v4; }
template <class T> int k1(T) { extern int v4; return v4; } template int k1(int);
template <class T> int k2(T) { extern int v4; return v4; } template int k2(int);
int g1() { extern int v4; return v4; }
int v4 = 2;
}
extern "C" { int v4 = 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d\n", a0::k1(0), a0::g1());
  printf("%d %d\n", a1::mm1(), a1::g1());
  printf("%d %d\n", a2::l1(), a2::g1());
  printf("%d %d\n", a3::C1<int>().f(), a3::g1());
  printf("%d %d %d\n", a4::k1(0), a4::k2(0), a4::g1());
}
