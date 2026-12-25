//@ expect: run
//@ strict-diags
//@ skip(clang): clang calls the extern "C" function in every one: 1
//@ stdout: 2
//@ stdout: 2 2
//@ stdout: 2 2
//@ stdout: 1 2
// [dcl.meaning.general]/3.5: a template that stands before the namespace's own
// declaration of the function and is first instantiated after it calls the
// namespace's own (2), although an inline namespace has the extern "C" function.
// One instantiated before it calls that (1). g++ calls the namespace's own in
// that one too (docs/status/deviations.md). WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
template <class T> int k1(T) { int h0(int); return h0(0); }
int h0(int);
template int k1(int);
int h0(int) { return 2; }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
template <class T> int k1(T) { int h1(int); return h1(0); }
template <class T> int d1(T) { int h1(T); return h1(0); }
int h1(int);
int h1(int) { return 2; }
}  // namespace a1
extern "C" int h1(int) { return 1; }

namespace a2 {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
struct M1 { template <class T> int m(T) { int h2(int); return h2(0); } };
template <class T> struct C1 { int f() { int h2(int); return h2(0); } };
int h2(int);
int h2(int) { return 2; }
}  // namespace a2
extern "C" int h2(int) { return 1; }

namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
template <class T> int k1(T) { int h3(int); return h3(0); } template int k1(int);
template <class T> int k2(T) { int h3(int); return h3(0); }
int h3(int);
int h3(int) { return 2; }
}  // namespace a3
extern "C" int h3(int) { return 1; }

int main() {
  printf("%d\n", a0::k1(0));
  printf("%d %d\n", a1::k1(0), a1::d1(0));
  printf("%d %d\n", a2::M1().m(0), a2::C1<int>().f());
  printf("%d %d\n", a3::k1(0), a3::k2(0));
}
