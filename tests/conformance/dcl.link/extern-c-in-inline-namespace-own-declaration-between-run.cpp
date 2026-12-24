// [dcl.meaning.general]/3.5: the namespace declares its own function between two
// templates. The block-scope declaration in the first one redeclares the inline
// namespace's extern "C" function, the one in the second the namespace's own. g++
// calls the namespace's own in the first one too (docs/status/deviations.md).
// WP-6270.
//@ skip(clang): clang calls the inline namespace's function in the second template too
//@ expect: run
//@ strict-diags
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 2 2
//@ stdout: 1 2
//@ stdout: 2 1 2
namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
template <class T> int k1(T) { int h0(int); return h0(0); } template int k1(int);
int h0(int);
template <class T> int k2(T) { int h0(int); return h0(0); } template int k2(int);
int h0(int) { return 2; }
}
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
template <class T> int k1(T) { int h1(int); return h1(0); } template int k1(int);
int h1(int);
int l1() { return [](auto) { int h1(int); return h1(0); }(0); }
int h1(int) { return 2; }
}
extern "C" int h1(int) { return 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
int l1() { return [](auto) { int h2(int); return h2(0); }(0); }
int h2(int);
struct M1 { template <class T> int m(T) { int h2(int); return h2(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int h2(int) { return 2; }
}
extern "C" int h2(int) { return 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
struct M1 { template <class T> int m(T) { int h3(int); return h3(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int h3(int);
template <class T> struct C1 { int f() { int h3(int); return h3(0); } }; template struct C1<int>;
template <class T> int d1(T) { int h3(T); return h3(0); } template int d1(int);
int h3(int) { return 2; }
}
extern "C" int h3(int) { return 1; }

namespace a4 {
inline namespace i { extern "C" void f4() { int h4(int); } extern "C" int h4(int); }
template <class T> int k1(T) { int h4(int); return h4(0); } template int k1(int);
int h4(int);
int g1() { int h4(int); return h4(0); }
int h4(int) { return 2; }
}
extern "C" int h4(int) { return 1; }

namespace a5 {
inline namespace i { extern "C" void f5() { int h5(int); } extern "C" int h5(int); }
int g1() { int h5(int); return h5(0); }
template <class T> int k1(T) { int h5(int); return h5(0); } template int k1(int);
int h5(int);
template <class T> int k2(T) { int h5(int); return h5(0); } template int k2(int);
int h5(int) { return 2; }
}
extern "C" int h5(int) { return 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d\n", a0::k1(0), a0::k2(0));
  printf("%d %d\n", a1::k1(0), a1::l1());
  printf("%d %d\n", a2::l1(), a2::mm1());
  printf("%d %d %d\n", a3::mm1(), a3::C1<int>().f(), a3::d1(0));
  printf("%d %d\n", a4::k1(0), a4::g1());
  printf("%d %d %d\n", a5::g1(), a5::k1(0), a5::k2(0));
}
