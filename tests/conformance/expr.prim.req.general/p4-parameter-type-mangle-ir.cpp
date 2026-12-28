// Itanium mangling of a requires-expression in a signature whose parameter
// type was substituted (`rQ`): the adjusted type is written, `int *` for
// `int[3]` and a pointer for a function type, as in clang 19 and 22
// (WP-6276).
//@ expect: ir
//@ std: c++20
template <class T> struct S {
  template <class U> void m3(U *, char (*)[requires(T t, U u) { t; u; } ? 1 : 2]) {}
  template <class U> auto m4(U *) -> char (*)[requires(T t, U u) { t + u; } ? 1 : 2] { return nullptr; }
  template <class U> void m13(U *, char (*)[requires(const T t, U u) { t; u; } ? 1 : 2]) {}
  template <class U> requires requires(T t, U u) { t; u; } void m1(U *) {}
};
template <class... T> struct P {
  template <class U> void p1(U *, char (*)[requires(U u, T... t) { u; } ? 1 : 2]) {}
};
void use(int *i, char (*one)[1]) {
  S<int[3]> a;
  a.m1(i);
  a.m3(i, one);
  a.m4(i);
  a.m13(i, one);
  S<int()> f;
  f.m1(i);
  f.m3(i, one);
  f.m4(i);
  S<int> n;
  n.m1(i);
  n.m3(i, one);
  n.m4(i);
  n.m13(i, one);
  P<int[3], int()> p;
  p.p1(i, one);
  P<int, long> q;
  q.p1(i, one);
}
