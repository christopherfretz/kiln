// [dcl.meaning.general]/3.5: a block-scope declaration in a template redeclares
// the namespace's own function if the namespace has declared one, although an
// inline namespace of it declared its extern "C" function of that type in a
// block and then at namespace scope; so does one in a plain function. g++ agrees
// (docs/status/deviations.md). WP-6270.
//@ skip(clang): clang calls the inline namespace's function in the templates
//@ expect: run
//@ strict-diags
//@ stdout: 2
//@ stdout: 2 2
//@ stdout: 2 2
//@ stdout: 2 2
//@ stdout: 2 2 2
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
int g1() { int h2(int); return h2(0); }
int h2(int);
template <class T> int k1(T) { int h2(int); return h2(0); } template int k1(int);
int h2(int) { return 2; }
}
extern "C" int h2(int) { return 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
int h3(int);
struct M1 { template <class T> int m(T) { int h3(int); return h3(0); } }; template int M1::m(int); int mm1() { return M1().m(0); }
int l1() { return [](auto) { int h3(int); return h3(0); }(0); }
int h3(int) { return 2; }
}
extern "C" int h3(int) { return 1; }

namespace a4 {
inline namespace i { extern "C" void f4() { int h4(int); } extern "C" int h4(int); }
int h4(int);
template <class T> struct C1 { int f() { int h4(int); return h4(0); } }; template struct C1<int>;
int g1() { int h4(int); return h4(0); }
template <class T> int d1(T) { int h4(T); return h4(0); } template int d1(int);
int h4(int) { return 2; }
}
extern "C" int h4(int) { return 1; }

extern "C" int printf(const char *, ...);
int main() {
  printf("%d\n", a0::k1(0));
  printf("%d %d\n", a1::g1(), a1::k1(0));
  printf("%d %d\n", a2::g1(), a2::k1(0));
  printf("%d %d\n", a3::mm1(), a3::l1());
  printf("%d %d %d\n", a4::C1<int>().f(), a4::g1(), a4::d1(0));
}
