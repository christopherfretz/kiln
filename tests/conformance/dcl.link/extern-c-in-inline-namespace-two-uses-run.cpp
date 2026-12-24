// [dcl.link]/6, [dcl.meaning.general]/3.5: block-scope declarations of one name
// in a plain function and in a template of a namespace whose inline namespace
// declares the extern "C" function. The plain one is the namespace's own, the one
// in a template the extern "C" one, in either order, also where the namespace
// defines its own afterwards. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 2 1 2
//@ stdout: 1 2 1
//@ stdout: 1 1 2
namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
int g1() { int h0(int); return h0(0); }
template <class T> int k1(T) { int h0(int); return h0(0); } template int k1(int);
int h0(int) { return 2; }
}
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
template <class T> int k1(T) { int h1(int); return h1(0); } template int k1(int);
int g1() { int h1(int); return h1(0); }
int h1(int) { return 2; }
}
extern "C" int h1(int) { return 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
int g1() { int h2(int); return h2(0); }
struct M1 { template <class T> int m(T) { int h2(int); return h2(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int h2(int) { return 2; }
}
extern "C" int h2(int) { return 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
struct M1 { template <class T> int m(T) { int h3(int); return h3(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int g1() { int h3(int); return h3(0); }
int h3(int) { return 2; }
}
extern "C" int h3(int) { return 1; }

namespace a4 {
inline namespace i { extern "C" void f4() { int h4(int); } extern "C" int h4(int); }
int g1() { int h4(int); return h4(0); }
int l1() { return [](auto) { int h4(int); return h4(0); }(0); }
int h4(int) { return 2; }
}
extern "C" int h4(int) { return 1; }

namespace a5 {
inline namespace i { extern "C" void f5() { int h5(int); } extern "C" int h5(int); }
int l1() { return [](auto) { int h5(int); return h5(0); }(0); }
int g1() { int h5(int); return h5(0); }
int h5(int) { return 2; }
}
extern "C" int h5(int) { return 1; }

namespace a6 {
inline namespace i { extern "C" void f6() { int h6(int); } extern "C" int h6(int); }
int g1() { int h6(int); return h6(0); }
template <class T> struct C1 { int f() { int h6(int); return h6(0); } }; template struct C1<int>;
int h6(int) { return 2; }
}
extern "C" int h6(int) { return 1; }

namespace a7 {
inline namespace i { extern "C" void f7() { int h7(int); } extern "C" int h7(int); }
template <class T> struct C1 { int f() { int h7(int); return h7(0); } }; template struct C1<int>;
int g1() { int h7(int); return h7(0); }
int h7(int) { return 2; }
}
extern "C" int h7(int) { return 1; }

namespace a8 {
inline namespace i { extern "C" void f8() { int h8(int); } extern "C" int h8(int); }
int g1() { int h8(int); return h8(0); }
template <class T> int d1(T) { int h8(T); return h8(0); } template int d1(int);
int h8(int) { return 2; }
}
extern "C" int h8(int) { return 1; }

namespace a9 {
inline namespace i { extern "C" void f9() { int h9(int); } extern "C" int h9(int); }
template <class T> int d1(T) { int h9(T); return h9(0); } template int d1(int);
int g1() { int h9(int); return h9(0); }
int h9(int) { return 2; }
}
extern "C" int h9(int) { return 1; }

namespace a10 {
inline namespace i { extern "C" void f10() { int h10(int); } extern "C" int h10(int); }
int g1() { int h10(int); return h10(0); }
template <class T> int k1(T) { int h10(int); return h10(0); } template int k1(int);
int g2() { int h10(int); return h10(0); }
int h10(int) { return 2; }
}
extern "C" int h10(int) { return 1; }

namespace a11 {
inline namespace i { extern "C" void f11() { int h11(int); } extern "C" int h11(int); }
template <class T> int k1(T) { int h11(int); return h11(0); } template int k1(int);
int g1() { int h11(int); return h11(0); }
template <class T> int k2(T) { int h11(int); return h11(0); } template int k2(int);
int h11(int) { return 2; }
}
extern "C" int h11(int) { return 1; }

namespace a12 {
inline namespace i { extern "C" void f12() { int h12(int); } extern "C" int h12(int); }
template <class T> int k1(T) { int h12(int); return h12(0); } template int k1(int);
template <class T> int k2(T) { int h12(int); return h12(0); } template int k2(int);
int g1() { int h12(int); return h12(0); }
int h12(int) { return 2; }
}
extern "C" int h12(int) { return 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d %d\n", a0::g1(), a0::k1(0));
  printf("%d %d\n", a1::k1(0), a1::g1());
  printf("%d %d\n", a2::g1(), a2::mm1());
  printf("%d %d\n", a3::mm1(), a3::g1());
  printf("%d %d\n", a4::g1(), a4::l1());
  printf("%d %d\n", a5::l1(), a5::g1());
  printf("%d %d\n", a6::g1(), a6::C1<int>().f());
  printf("%d %d\n", a7::C1<int>().f(), a7::g1());
  printf("%d %d\n", a8::g1(), a8::d1(0));
  printf("%d %d\n", a9::d1(0), a9::g1());
  printf("%d %d %d\n", a10::g1(), a10::k1(0), a10::g2());
  printf("%d %d %d\n", a11::k1(0), a11::g1(), a11::k2(0));
  printf("%d %d %d\n", a12::k1(0), a12::k2(0), a12::g1());
}
