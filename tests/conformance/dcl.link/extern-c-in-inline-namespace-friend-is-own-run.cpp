//@ expect: run
//@ strict-diags
//@ skip(clang): clang calls the inline namespace's function in the templates
//@ stdout: 2 2
//@ stdout: 2 2
// [namespace.memdef]/3: a friend declaration after the inline namespace's
// declares the namespace's own function, so a block-scope declaration in a later
// template redeclares that, as after a declaration at namespace scope. g++ agrees
// (docs/status/deviations.md). WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
struct S { friend int h0(int); };
template <class T> int k(T) { int h0(int); return h0(1); }
int g() { int h0(int); return h0(1); }
int h0(int) { return 2; }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
template <class T> struct S { friend int h1(int); };
template struct S<int>;
template <class T> int k(T) { int h1(int); return h1(1); }
int g() { int h1(int); return h1(1); }
int h1(int) { return 2; }
}  // namespace a1
extern "C" int h1(int) { return 1; }

int main() {
  printf("%d %d\n", a0::k(0), a0::g());
  printf("%d %d\n", a1::k(0), a1::g());
}
