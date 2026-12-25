//@ expect: run
//@ strict-diags
//@ stdout: 2
//@ stdout: 2 2
//@ stdout: 2 2 2
//@ stdout: 2
// [dcl.meaning.general]/3.5: the namespace's own declaration stands before those of
// the inline namespace. A block-scope declaration in a plain function redeclares
// the namespace's own, and for a function one in a template does if the namespace
// has declared it again. clang and g++ agree. WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
int h0(int);
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
int g1() { int h0(int); return h0(0); }
int h0(int) { return 2; }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
int h1(int) { return 2; }
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
int g1() { int h1(int); return h1(0); }
int g2() { int h1(int); return h1(0); }
}  // namespace a1
extern "C" int h1(int) { return 1; }

namespace a2 {
int h2(int);
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
int h2(int);
int g1() { int h2(int); return h2(0); }
template <class T> int k1(T) { int h2(int); return h2(0); } template int k1(int);
struct M1 { template <class T> int m(T) { int h2(int); return h2(0); } };
int h2(int) { return 2; }
}  // namespace a2
extern "C" int h2(int) { return 1; }

namespace a3 {
extern int v3;
inline namespace i { extern "C" void f3() { extern int v3; } extern "C" int v3; }
int g1() { extern int v3; return v3; }
int v3 = 2;
}  // namespace a3
extern "C" { int v3 = 1; }

int main() {
  printf("%d\n", a0::g1());
  printf("%d %d\n", a1::g1(), a1::g2());
  printf("%d %d %d\n", a2::g1(), a2::k1(0), a2::M1().m(0));
  printf("%d\n", a3::g1());
}
