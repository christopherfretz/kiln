//@ expect: run
//@ strict-diags
//@ skip(clang): clang declares a::h and a::v, undefined, after the inline namespace's block
//@ stdout: 1 1 1 1
//@ stdout: 3 3 3 3
//@ stdout: 2 2 2 2
// The same, used in a function that is no template, and for a variable, where a
// block of an inline namespace declared the C entity first: the block of the
// namespace itself declared it too ([dcl.link]/6). So a definition of the
// namespace defines the C function. As in GCC. WP-6270.
extern "C" int printf(const char *, ...);

namespace a {
inline namespace i { extern "C" { int u1() { int h(int); return h(1); } } }
extern "C" { int u2() { int h(int); return h(1); } }
int h(int);
int p() { int h(int); return h(1); }
int q() { return h(1); }
}  // namespace a
extern "C" int h(int) { return 1; }

namespace b {
inline namespace i { extern "C" { int u3() { extern int v; return v; } } }
extern "C" { int u4() { extern int v; return v; } }
extern int v;
template <class T> int t(T) { extern int v; return v; }
int p() { extern int v; return v; }
}  // namespace b
extern "C" { int v = 3; }

namespace c {
inline namespace i { extern "C" { int u5() { int h2(int); return h2(1); } } }
extern "C" { int u6() { int h2(int); return h2(1); } }
int h2(int) { return 2; }
template <class T> int t(T) { int h2(int); return h2(1); }
int p() { int h2(int); return h2(1); }
}  // namespace c

int main() {
  printf("%d %d %d %d\n", a::u1(), a::u2(), a::p(), a::q());
  printf("%d %d %d %d\n", b::u3(), b::u4(), b::t(0), b::p());
  printf("%d %d %d %d\n", c::u5(), c::u6(), c::t(0), c::p());
}
