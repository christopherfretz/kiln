//@ expect: run
//@ strict-diags
//@ skip(clang): clang names the namespace's own in every one: 2
//@ stdout: 1 1
//@ stdout: 1 1 1
//@ stdout: 1
//@ stdout: 1
// The namespace's own declaration stands before those of the inline namespace.
// [dcl.meaning.general]/3.5 has a block-scope declaration in a template redeclare
// the namespace's own (2), as g++ and clang do. kiln takes the one declared last,
// the extern "C" one (1), as it does without a block in the inline namespace
// (WP-6316, docs/status/deviations.md). The plain functions are in
// extern-c-in-inline-namespace-own-declaration-first-run.cpp. WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
int h0(int);
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
template <class T> int k1(T) { int h0(int); return h0(0); } template int k1(int);
template <class T> int d1(T) { int h0(T); return h0(0); } template int d1(int);
int h0(int) { return 2; }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
int h1(int) { return 2; }
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
struct M1 { template <class T> int m(T) { int h1(int); return h1(0); } };
template <class T> struct C1 { int f() { int h1(int); return h1(0); } };
int l1() { return [](auto) { int h1(int); return h1(0); }(0); }
}  // namespace a1
extern "C" int h1(int) { return 1; }

namespace a2 {
extern int v2;
inline namespace i { extern "C" void f2() { extern int v2; } extern "C" int v2; }
template <class T> int k1(T) { extern int v2; return v2; } template int k1(int);
int v2 = 2;
}  // namespace a2
extern "C" { int v2 = 1; }

namespace a3 {
extern int v3;
inline namespace i { extern "C" void f3() { extern int v3; } extern "C" int v3; }
extern int v3;
struct M1 { template <class T> int m(T) { extern int v3; return v3; } };
int v3 = 2;
}  // namespace a3
extern "C" { int v3 = 1; }

int main() {
  printf("%d %d\n", a0::k1(0), a0::d1(0));
  printf("%d %d %d\n", a1::M1().m(0), a1::C1<int>().f(), a1::l1());
  printf("%d\n", a2::k1(0));
  printf("%d\n", a3::M1().m(0));
}
