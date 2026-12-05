// WP-4574: alias substitution preserves written template argument expressions
// and the explicitly supplied arguments of the function template.
//@ skip(gcc): GCC 16.1 rejects the explicitly supplied pack in the calls to k
template<auto... V> struct W {};
template<class T, decltype(T{} + 0L)... Ns> using P = W<Ns...>;
template<class T, decltype(T{} + 0L) H, decltype(H + 0ULL)... Ns>
using M = W<H, Ns...>;

template<class T> void e(P<T>) {}
template<class T> void m(M<T, 1, 2, 3>) {}
template<class T> void concrete(M<int, 1, 2, 3>) {}
template<class T, T... Is> void k(P<T, Is...>) {
  static_assert((__is_same(decltype(Is), T) && ...));
}

template<class T, class... U> using Q = W<>;
template<class T> void empty(Q<T>, W<>) {}
template<class T> void direct(W<>) {}
template<class T> using Values = W<1, 2>;
template<class T> void values(Values<T>, W<1, 2>) {}
template<class A, class B> using First = A;
template<class T> void through_first(First<W<1, 2>, T>, W<1, 2>) {}

void use() {
  e<int>(W<>{});
  m<int>(W<1L, 2ULL, 3ULL>{});
  concrete<int>(W<1L, 2ULL, 3ULL>{});
  k<short, 1, 2>(W<1L, 2L>{});
  k<short, 1L, 2L>(W<1L, 2L>{});
  empty<int>({}, {});
  direct<int>({});
  values<int>({}, {});
  through_first<int>({}, {});
}
