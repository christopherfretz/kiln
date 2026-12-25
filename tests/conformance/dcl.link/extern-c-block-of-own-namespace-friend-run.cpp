//@ expect: run
//@ strict-diags
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 2
//@ stdout: 1 1
//@ stdout: 1 2
// A block-scope declaration written in `extern "C"` redeclares the C function of
// another namespace ([dcl.link]/6). An unqualified friend after it still declares
// a function of its namespace, as in clang; by [basic.link]/8 it would correspond
// to the block-scope one, as in GCC (spec/sema.md). It redeclares one that a
// block of its namespace declared first, but no inline namespace after that.
// WP-6270.
extern "C" int printf(const char *, ...);

extern "C" int h0(int);
namespace a0 {
extern "C" { int u() { int h0(int); return h0(1); } }
struct S { friend int h0(int); };
int w() { int h0(int); return h0(1); }
int h0(int) { return 2; }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
inline namespace i { extern "C" int h1(int); }
extern "C" { int u1() { int h1(int); return h1(1); } }
struct S { friend int h1(int); };
int w() { int h1(int); return h1(1); }
int h1(int) { return 2; }
}  // namespace a1
extern "C" int h1(int) { return 1; }

extern "C" int h2(int);
namespace a2 {
extern "C" { int u2() { int h2(int); return h2(1); } }
template <class T> struct S { friend int h2(int); };
template struct S<int>;
int w() { int h2(int); return h2(1); }
int h2(int) { return 2; }
}  // namespace a2
extern "C" int h2(int) { return 1; }

namespace a3 {
extern "C" { int u3() { int h3(int); return h3(1); } }
struct S { friend int h3(int); };
int w() { int h3(int); return h3(1); }
}  // namespace a3
extern "C" int h3(int) { return 1; }

namespace a4 {
extern "C" { int u4() { int h4(int); return h4(1); } }
inline namespace i { extern "C" int h4(int); }
struct S { friend int h4(int); };
int w() { int h4(int); return h4(1); }
int h4(int) { return 2; }
}  // namespace a4
extern "C" int h4(int) { return 1; }

int main() {
  printf("%d %d\n", a0::u(), a0::w());
  printf("%d %d\n", a1::u1(), a1::w());
  printf("%d %d\n", a2::u2(), a2::w());
  printf("%d %d\n", a3::u3(), a3::w());
  printf("%d %d\n", a4::u4(), a4::w());
}
