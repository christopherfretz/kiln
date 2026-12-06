// WP-4530. A rejected deduction can determine an otherwise successful
// lookup or satisfaction check. Keep its reached occurrences and charge
// the key that used the result. PROOF changes each decision by supplying
// the overload or nested name that was missing.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: rejected-deduction-account.refs

namespace evidence {
struct X {
  using s = int;
#ifdef PROOF
  using missing = int;
#endif
};
int h(X);
#ifdef PROOF
int g(X);
int check(X);
int find_value(X);
#endif

template<class T> auto pick(T t) -> decltype(h(t), g(t), 0);
long pick(...);
template<class T> concept ViaOverload = __is_same(decltype(pick(T{})), int);

template<class...> using void_t = void;
template<class T, class = void> struct Names { static constexpr bool value = false; };
template<class T> struct Names<T, void_t<typename T::s, typename T::missing>> {
  static constexpr bool value = true;
};
template<class T> concept ViaNames = Names<T>::value;
}

namespace evidence {
template<class T> T make();
int *result(...);
#ifdef PROOF
long *result(int);
#endif
template<class T, class = void> struct Pointers { static constexpr bool value = false; };
template<class T> struct Pointers<T, void_t<decltype(*(long**)nullptr = result(make<T>()))>> {
  static constexpr bool value = true;
};
#ifdef WARM
inline constexpr bool warm = Pointers<int>::value;
#endif
template<class T> concept ViaMismatch = Pointers<T>::value;
template<class T> concept ViaCachedMismatch = Pointers<T>::value;

template<class T, class = void> constexpr bool matched_value = false;
template<class T> constexpr bool matched_value<T, void_t<decltype(find_value(T{}))>> = true;
#ifdef WARM
inline constexpr bool warm_value = matched_value<X>;
#endif
template<class T> concept ViaValue = matched_value<T>;
template<class T> concept ViaCachedValue = matched_value<T>;

template<class T, class = void> struct Constraints { static constexpr bool value = false; };
template<class T> requires requires(T t) { check(t); }
struct Constraints<T, void> { static constexpr bool value = true; };
template<class T> concept ViaConstraint = Constraints<T>::value;

#ifdef PROOF
static_assert(ViaOverload<X> && ViaNames<X> && ViaMismatch<int> && ViaCachedMismatch<int>
              && ViaValue<X> && ViaCachedValue<X> && ViaConstraint<X>);
#else
static_assert(!ViaOverload<X> && !ViaNames<X> && !ViaMismatch<int> && !ViaCachedMismatch<int>
              && !ViaValue<X> && !ViaCachedValue<X> && !ViaConstraint<X>);
#endif
}
