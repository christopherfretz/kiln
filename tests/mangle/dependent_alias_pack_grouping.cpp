// WP-4574: an unused alias can profile the same integer literals before
// another alias substitutes them as dependent non-type arguments.
template<auto... V> struct W {};
template<auto... V> struct X {};
template<int Tag, auto... V> struct Fixed {};
namespace ns { template<auto... V> struct NW {}; }

template<class T, decltype(T{} + 0L)... Ns> using Before = W<1, 2, Ns...>;
template<class T, decltype(T{} + 0L)... Ns> using Q = X<Ns...>;
template<class T, decltype(T{} + 0L)... Ns> using NQ = ns::NW<Ns...>;
template<class T> void n2(Q<T, 1, 2>) {}
template<class T> void nq(NQ<T, 1, 2>) {}
template<class T, decltype(T{} + 0L)... Ns> using WithFixed = Fixed<7, Ns...>;
template<class T> void prefix(WithFixed<T, 1, 2>) {}

// The same written integers in a concrete specialization stay ungrouped
// when instantiation-dependent alias sugar preserves its spelling.
template<class T> using Concrete = X<1, 2>;
template<class T> void plain(Concrete<T>) {}

// Exercise the reverse profiling order with different integers.
template<class T> void n3(Q<T, 3, 4>) {}
template<class T, decltype(T{} + 0L)... Ns> using After = W<3, 4, Ns...>;

void use() {
  n2<int>(X<1L, 2L>{});
  nq<int>(ns::NW<1L, 2L>{});
  prefix<int>(Fixed<7, 1L, 2L>{});
  plain<int>(X<1, 2>{});
  n3<int>(X<3L, 4L>{});
}
