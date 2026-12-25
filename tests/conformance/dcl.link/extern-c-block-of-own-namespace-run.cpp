//@ expect: run
//@ strict-diags
//@ stdout: 1 1 1
//@ stdout: 1 1 1 1
//@ stdout: 1 1 1
// A block-scope declaration written in `extern "C"` declares the C function in
// its namespace ([dcl.link]/6, [basic.link]/8), and a later declaration of the
// namespace redeclares it, whether a block of an inline namespace declared it
// before that, after that or not at all. WP-6270.
extern "C" int printf(const char *, ...);

namespace a0 {
inline namespace i { extern "C" { int u1() { int h0(int); return h0(1); } } }
extern "C" { int u2() { int h0(int); return h0(1); } }
int h0(int);
template <class T> int t(T) { int h0(int); return h0(1); }
}  // namespace a0
extern "C" int h0(int) { return 1; }

namespace a1 {
extern "C" { int u3() { int h1(int); return h1(1); } }
inline namespace i { extern "C" { int u4() { int h1(int); return h1(1); } } }
int h1(int);
template <class T> int t(T) { int h1(int); return h1(1); }
int p() { int h1(int); return h1(1); }
}  // namespace a1
extern "C" int h1(int) { return 1; }

namespace a2 {
extern "C" { int u5() { int h2(int); return h2(1); } }
int h2(int);
template <class T> int t(T) { int h2(int); return h2(1); }
int p() { int h2(int); return h2(1); }
}  // namespace a2
extern "C" int h2(int) { return 1; }

int main() {
  printf("%d %d %d\n", a0::u1(), a0::u2(), a0::t(0));
  printf("%d %d %d %d\n", a1::u3(), a1::u4(), a1::t(0), a1::p());
  printf("%d %d %d\n", a2::u5(), a2::t(0), a2::p());
}
