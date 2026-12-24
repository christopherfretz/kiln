// Open (WP-6341): as redeclared-after-using-late-default-run.cpp, where the
// added default argument makes a second function viable and the call is
// ambiguous. clang 22 and 19 and GCC 13, 14 and 16.1 accept the first four
// calls and call m(int); the member name is not dependent, so the program is
// ill-formed, no diagnostic required ([temp.res.general]/2). The last two
// calls have the argument `this`: GCC rejects them too, clang accepts them
// (WP-5941 pins the forms).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 22:26 error "call to member function 'm' is ambiguous"
//@ diag: 23:54 error "call to member function 'm' is ambiguous"
//@ diag: 24:34 error "call to member function 'm' is ambiguous"
//@ diag: 25:43 error "call to member function 'm' is ambiguous"
//@ diag: 29:38 error "call to member function 'k' is ambiguous"
//@ diag: 30:27 error "call to member function 'k' is ambiguous"
//@ skip(clang): clang does not see the default argument
// clang-format off
struct B { int m(int, int); int m(int); };
struct K { int k(const void *, int); int k(const void *, ...); };
template <class T> struct X : B {
  using B::m;
  int size(T t) { return m(int(sizeof(t))); }
  int lambda() { return [](auto, X<T> &o) { return o.m(0); }(0, *this); }
  friend int fr(X &o) { return o.m(0); }
  friend int frt(X<T> &o, int) { return o.m(0); }
};
template <class T> struct Y : K {
  using K::k;
  int this_argument() { return this->k(this); }
  int implicit() { return k(this); }
};
int B::m(int, int b = 5) { return b; }
int B::m(int) { return 2; }
int K::k(const void *, int b = 5) { return b; }
int K::k(const void *, ...) { return 2; }
int use(X<int> &x, Y<int> &y) {
  return x.size(0) + x.lambda() + fr(x) + frt(x, 0) + y.this_argument() + y.implicit();
}
