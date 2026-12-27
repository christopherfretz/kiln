// [class.mem.general]/7, [temp.res.general]/6: a cast to a dependent type, the
// computation of a trait where the error of an exception specification is held,
// and the instantiation need the same default member initializers, in this
// order. The initializer whose computation was put back is computed again: every
// value is right, and what the first use counted is not lost or repeated
// (WP-5832).
//@ std: c++20
//@ expect: run
//@ stdout: 1 1 2 1
//@ skip(clang): clang diagnoses the error at the definition
extern "C" int printf(const char *, ...);
int made;
template <class U> struct Q { Q() = default; Q(const Q &) noexcept(sizeof(U) == 4) {} int q = 1; };
template <class U> Q<U> &q() noexcept { static Q<U> x; return x; }
template <class U> int used() noexcept { return ++made, 1; }
template <class U> struct P { int k = (used<U>(), Q<U>(q<U>()).q); };
template <class U> struct W { P<U> p; operator int() const { return p.k; } };
struct Later;
// The dependent cast is the first to need the initializers, then the trait's
// computation, where the error is held, then the instantiation.
template <class T> int f(int n) {
  int a = (int)(W<int>().p.k + T(0));
  int b = (T)W<int>();
  bool c = __is_nothrow_constructible(W<Later>);
  bool d = (T)__is_nothrow_constructible(W<Later>) != T(0);
  return a + b + (c == d) - 2;
}
struct Later { int i; };
int main() {
  int r = f<int>(0);
  int m = made;
  W<Later> w;
  printf("%d %d %d %d\n", r, (int)w, m, made - m);
}
