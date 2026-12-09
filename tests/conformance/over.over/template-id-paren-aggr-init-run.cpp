// [over.over]/1, /3, [dcl.init.aggr], [dcl.init.general]/16.6.2.2,
// [basic.def.odr]/3, /7, [temp.inst]/5: C++20 parenthesized aggregate
// initialization casts (`S(&g<int>)`, `static_cast<S>(&g<int>)`,
// `(S)&g<int>`) first run a verify-only trial before building the real
// initialization; the trial must not consume the caller's provisional
// template-id use. Likewise, speculative type-trait, requires-expression,
// and nested constant-expression evaluations in sibling arguments must
// preserve uncommitted provisional template-id uses.
//@ std: c++20
//@ expect: run
template<class T> int g(T x) { return x + 1; }
template<class T> int f(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T, class U> int f(T x, U y) { return x + int(y); }

struct S { int (*p)(int); };
struct S2 { int (*p)(int, long); };

struct A {
  A(int) noexcept(true) {}
};

template<class X> int use_aggr() {
  int r1 = X(&g<int>).p(1) - 2;
  int r2 = static_cast<X>(&g<int>).p(1) - 2;
  int r3 = ((X)&g<int>).p(1) - 2;
  return r1 + r2 + r3;
}

template<class X> int use_retarget() {
  int r1 = X(&f<int>).p(1, 2L) - 3;
  int r2 = static_cast<X>(&f<int>).p(1, 2L) - 3;
  int r3 = ((X)&f<int>).p(1, 2L) - 3;
  return r1 + r2 + r3;
}

int take_bool(int (*p)(int), bool b) { return p(1) - (b ? 2 : 99); }
int take_size(int (*p)(int), unsigned long n) { return p(1) - (n == sizeof(int) ? 2 : 99); }

int main() {
  S s1 = S(&g<int>);
  S s2 = static_cast<S>(&g<int>);
  S s3 = (S)&g<int>;

  S2 t1 = S2(&f<int>);
  S2 t2 = static_cast<S2>(&f<int>);
  S2 t3 = (S2)&f<int>;

  int r = 0;
  r += (s1.p(1) - 2) + (s2.p(1) - 2) + (s3.p(1) - 2);
  r += (t1.p(1, 2L) - 3) + (t2.p(1, 2L) - 3) + (t3.p(1, 2L) - 3);
  r += use_aggr<S>();
  r += use_retarget<S2>();
  r += take_bool(&g<int>, __is_constructible(A, int));
  r += take_bool(&g<int>, __is_nothrow_constructible(A, int));
  r += take_bool(&g<int>, requires { A(0); });
  r += take_size(&g<int>, sizeof(__type_pack_element<0, int>));
  return r;
}
