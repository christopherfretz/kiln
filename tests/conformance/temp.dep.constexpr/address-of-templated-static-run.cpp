// [temp.dep.constexpr]/5, [dcl.stc]/3 (WP-5147): `&s` of a templated object
// with static storage duration is value-dependent, so a type that names it
// (`X<&s>`, an array bound, a value computed from the address) is dependent,
// and each specialization's type names that specialization's own object.
// Kiln shared the template definition's type: `f<int>` and `f<long>` both
// returned the definition's `s`. A reference parameter bound to such an
// object needs the object itself, so it is dependent whatever the object's
// type or constness (`R<s>`, `RC<cs>` with `static const int cs`, `RS<m>`
// with a class template's `static const S m`, also when the parameter's
// type is a reference only once the arguments before it are substituted),
// and so is an array or function converted to a pointer. A constant passed
// by value (`TC<N>`) stays a value: one type for every specialization.
// Each specialization also keeps one type: substituting twice, or spelling
// the specialization outside, names it.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 ok
#include <cstdio>
struct S { int a; };
template <int *P> struct X { static int *get() { return P; } };
template <int &P> struct R { static int *get() { return &P; } };
template <const int &P> struct RC { static const void *get() { return &P; } };
template <const double &P> struct RD { static const void *get() { return &P; } };
template <const S &P> struct RS { static const void *get() { return &P; } };
template <int V> struct TC { static constexpr int v = V; };
template <class U> struct id { using type = U; };
template <class U> using ref_t = U &;
template <class U, typename id<U>::type P> struct Y { static const void *get() { return &P; } };
template <class U, ref_t<U> P> struct Z { static const void *get() { return &P; } };
template <class T> int *f() { static int s; return X<&s>::get(); }
template <class T> int *g() { static int s; return R<s>::get(); }
template <class T> int *h() { static int a[2]; return X<a>::get(); }
template <class T> int *l() {
  static int s;
  auto lam = [](auto) { return X<&s>::get(); };
  return lam(0);
}
template <class T> int *m() {
  auto lam = [](auto) { static int t; return X<&t>::get(); };
  return lam(0);
}
template <class T> int *n() {
  static int s;
  struct L { static int *get() { return X<&s>::get(); } };
  return L::get();
}
template <class T> const void *c1() { static const int cs = 1; return RC<cs>::get(); }
template <class T> const void *c2() { static constexpr int c = 2; return RC<c>::get(); }
template <class T> const void *c3() { static const S s{3}; return RS<s>::get(); }
template <class T> const void *c4() { static const double d = 4.5; return RD<d>::get(); }
template <class T> const void *c5() { static int s; return Y<int &, s>::get(); }
template <class T> const void *c6() { static const int cs = 6; return Z<const int, cs>::get(); }
template <class T> auto ty() { static int s; return X<&s>{}; }
template <class T> auto tyy() { static const int cs = 1; return Y<const int &, cs>{}; }
template <class T> auto tyz() { static int s; return Z<int, s>{}; }
template <class T> auto tyv() { static constexpr int N = 9; return Y<int, N>{}; }
template <class T> auto tyc() { static const int cs = 1; return RC<cs>{}; }
template <class T> auto tyn() { static constexpr int N = 7; return TC<N>{}; }
template <class T> struct C {
  static int v;
  static const S m;
  static constexpr int N = 8;
  using A = X<&v>;
  using B = R<v>;
  using M = RS<m>;
  using K = RC<N>;
  using V = TC<N>;
};
template <class T> int C<T>::v;
template <class T> const S C<T>::m{5};

static_assert(!__is_same(decltype(ty<int>()), decltype(ty<long>())));
static_assert(__is_same(decltype(ty<int>()), decltype(ty<int>())));
static_assert(!__is_same(decltype(tyc<int>()), decltype(tyc<long>())));
static_assert(__is_same(decltype(tyc<int>()), decltype(tyc<int>())));
static_assert(__is_same(decltype(tyn<int>()), decltype(tyn<long>())));
static_assert(__is_same(decltype(tyn<int>()), TC<7>));
static_assert(!__is_same(decltype(tyy<int>()), decltype(tyy<long>())));
static_assert(__is_same(decltype(tyy<int>()), decltype(tyy<int>())));
static_assert(!__is_same(decltype(tyz<int>()), decltype(tyz<long>())));
static_assert(__is_same(decltype(tyv<int>()), decltype(tyv<long>())));
static_assert(__is_same(decltype(tyv<int>()), Y<int, 9>));
static_assert(!__is_same(C<int>::A, C<long>::A));
static_assert(__is_same(C<int>::A, X<&C<int>::v>));
static_assert(__is_same(C<int>::B, R<C<int>::v>));
static_assert(!__is_same(C<int>::M, C<long>::M));
static_assert(__is_same(C<int>::M, RS<C<int>::m>));
static_assert(!__is_same(C<int>::K, C<long>::K));
static_assert(__is_same(C<int>::K, RC<C<int>::N>));
static_assert(__is_same(C<int>::V, C<long>::V));
static_assert(__is_same(C<int>::V, TC<8>));

int main() {
  int *p[] = {f<int>(), f<long>(), g<int>(), g<long>(), h<int>(), h<long>(),
              l<int>(), l<long>()};
  const void *q[] = {c1<int>(), c1<long>(), c2<int>(), c2<long>(), c3<int>(), c3<long>(),
                     c4<int>(), c4<long>(), c5<int>(), c5<long>(), c6<int>(), c6<long>()};
  for (int i = 0; i < 8; ++i) *p[i] = i + 1;
  for (int i = 0; i < 8; ++i) std::printf("%d ", *p[i]);
  for (int i = 0; i < 12; ++i) std::printf("%d ", i + 9 - 8 * (q[i] == q[i ^ 1]));
  bool ok = p[0] != p[1] && p[2] != p[3] && p[4] != p[5] && p[6] != p[7] &&
            m<int>() != m<long>() && n<int>() != n<long>() &&
            C<int>::A::get() == &C<int>::v && C<long>::B::get() == &C<long>::v &&
            C<int>::M::get() == &C<int>::m && C<long>::M::get() == &C<long>::m &&
            C<int>::K::get() == &C<int>::N && C<long>::K::get() == &C<long>::N &&
            f<int>() == p[0];
  std::printf("%s\n", ok ? "ok" : "BAD");
}
