// [dcl.link]/6, [dcl.meaning.general]/3.5: a block-scope declaration in a
// template redeclares the inline namespace's extern "C" function also where the
// namespace has declared its own of that name, before the first use or between
// two; one in a plain function redeclares the namespace's own. WP-6270.
//@ expect: run
//@ strict-diags
//@ stdout: 1
//@ stdout: 2 1
//@ stdout: 1 1
//@ stdout: 2 1
//@ stdout: 1 2
//@ stdout: 1 1
//@ stdout: 1 1
//@ stdout: 1 2 1
namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
int h0(int);
template <class T> int k1(T) { int h0(int); return h0(0); } template int k1(int);
int h0(int) { return 2; }
}
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
int h1(int);
int g1() { int h1(int); return h1(0); }
template <class T> int k1(T) { int h1(int); return h1(0); } template int k1(int);
int h1(int) { return 2; }
}
extern "C" int h1(int) { return 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
template <class T> int k1(T) { int h2(int); return h2(0); } template int k1(int);
int h2(int);
template <class T> int k2(T) { int h2(int); return h2(0); } template int k2(int);
int h2(int) { return 2; }
}
extern "C" int h2(int) { return 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
int g1() { int h3(int); return h3(0); }
int h3(int);
template <class T> int k1(T) { int h3(int); return h3(0); } template int k1(int);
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
template <class T> int k1(T) { int h5(int); return h5(0); } template int k1(int);
int h5(int);
int l1() { return [](auto) { int h5(int); return h5(0); }(0); }
int h5(int) { return 2; }
}
extern "C" int h5(int) { return 1; }

namespace a6 {
inline namespace i { extern "C" void f6() { int h6(int); } extern "C" int h6(int); }
int l1() { return [](auto) { int h6(int); return h6(0); }(0); }
int h6(int);
struct M1 { template <class T> int m(T) { int h6(int); return h6(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int h6(int) { return 2; }
}
extern "C" int h6(int) { return 1; }

namespace a7 {
inline namespace i { extern "C" void f7() { int h7(int); } extern "C" int h7(int); }
int h7(int);
template <class T> struct C1 { int f() { int h7(int); return h7(0); } }; template struct C1<int>;
int g1() { int h7(int); return h7(0); }
template <class T> int d1(T) { int h7(T); return h7(0); } template int d1(int);
int h7(int) { return 2; }
}
extern "C" int h7(int) { return 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d\n", a0::k1(0));
  printf("%d %d\n", a1::g1(), a1::k1(0));
  printf("%d %d\n", a2::k1(0), a2::k2(0));
  printf("%d %d\n", a3::g1(), a3::k1(0));
  printf("%d %d\n", a4::k1(0), a4::g1());
  printf("%d %d\n", a5::k1(0), a5::l1());
  printf("%d %d\n", a6::l1(), a6::mm1());
  printf("%d %d %d\n", a7::C1<int>().f(), a7::g1(), a7::d1(0));
}
