//@ expect: run
//@ strict-diags
//@ skip(clang): clang declares another function there, and with the namespace's block declaration in between
//@ stdout: 1 1 1
//@ stdout: 1 1 1
//@ stdout: 1
//@ stdout: 1 1
//@ stdout: 1
// [dcl.link]/6, [basic.link]/8: a namespace has its own declaration of the
// extern "C" entity, and an inline namespace of it, reopened, declares the entity
// again after it. A block-scope declaration in the namespace redeclares it, as in
// GCC (docs/status/deviations.md). WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" void f0() { int h0(int); } }
extern "C" int h0(int);
inline namespace i { extern "C" int h0(int); }
int g() { int h0(int); return h0(1); }
int l() { return [] { int h0(int); return h0(1); }(); }
template <class T> int k(T) { int h0(int); return h0(1); }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" void f1() { extern int v1; } }
extern "C" int v1;
inline namespace i { extern "C" int v1; }
int g() { extern int v1; return v1; }
int l() { return [] { extern int v1; return v1; }(); }
template <class T> int k(T) { extern int v1; return v1; }
}  // namespace a1
extern "C" { int v1 = 1; }

inline namespace n { extern "C" void f2() { extern int v2; } }
extern "C" int v2;
inline namespace n { extern "C" { int v2 = 1; } }
int g2() { extern int v2; return v2; }

namespace a3 {  // the declaration of `a3` is one in a block
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
extern "C" { int u3() { int h3(int); return h3(1); } }
int g() { int h3(int); return h3(1); }
}  // namespace a3
extern "C" int h3(int) { return 1; }

namespace a4 {  // and a friend redeclares it
inline namespace i { extern "C" int h4(int); }
extern "C" int h4(int);
inline namespace i { extern "C" int h4(int); }
struct S { friend int h4(int); };
int g() { int h4(int); return h4(1); }
}  // namespace a4
extern "C" int h4(int) { return 1; }

int main() {
  printf("%d %d %d\n", a0::g(), a0::l(), a0::k(0));
  printf("%d %d %d\n", a1::g(), a1::l(), a1::k(0));
  printf("%d\n", g2());
  printf("%d %d\n", a3::u3(), a3::g());
  printf("%d\n", a4::g());
}
