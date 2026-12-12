// [temp.dep.constexpr]/5, [dcl.stc]/3 (WP-5147): `&s` of a templated object
// with static storage duration is value-dependent, so a type that names it
// (`X<&s>`, an array bound, a value computed from the address) is dependent,
// and each specialization's type names that specialization's own object.
// Kiln shared the template definition's type: `f<int>` and `f<long>` both
// returned the definition's `s`. A reference argument (`R<s>`), an array
// converted to a pointer and a class template's static data member are
// dependent the same way. Each specialization also keeps one type:
// substituting twice, or spelling the specialization outside, names it.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 4 5 6 7 8 9 10 ok
#include <cstdio>
template <int *P> struct X { static int *get() { return P; } };
template <int &P> struct R { static int *get() { return &P; } };
template <class T> int *f() { static int s; return X<&s>::get(); }
template <class T> int *g() { static int s; return R<s>::get(); }
template <class T> int *h() { static int a[2]; return X<a>::get(); }
template <class T> int *k() { static int a[2]; return X<&a[1]>::get(); }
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
template <class T> auto ty() { static int s; return X<&s>{}; }
template <class T> struct C {
  static int v;
  using A = X<&v>;
  using B = R<v>;
};
template <class T> int C<T>::v;

static_assert(!__is_same(decltype(ty<int>()), decltype(ty<long>())));
static_assert(__is_same(decltype(ty<int>()), decltype(ty<int>())));
static_assert(!__is_same(C<int>::A, C<long>::A));
static_assert(__is_same(C<int>::A, X<&C<int>::v>));
static_assert(__is_same(C<int>::B, R<C<int>::v>));

int main() {
  int *p[] = {f<int>(), f<long>(), g<int>(), g<long>(), h<int>(), h<long>(),
              k<int>(), k<long>(), l<int>(), l<long>()};
  for (int i = 0; i < 10; ++i) *p[i] = i + 1;
  for (int i = 0; i < 10; ++i) std::printf("%d ", *p[i]);
  bool ok = p[0] != p[1] && p[2] != p[3] && p[4] != p[5] && p[6] != p[7] && p[8] != p[9] &&
            m<int>() != m<long>() && n<int>() != n<long>() &&
            C<int>::A::get() == &C<int>::v && C<long>::B::get() == &C<long>::v &&
            f<int>() == p[0];
  std::printf("%s\n", ok ? "ok" : "BAD");
}
