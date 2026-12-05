// WP-4557: each element uses the substituted non-type parameter type.
//@ expect: compile-ok
//@ strict-diags
//@ std: c++20
using Size = decltype(sizeof(0));
template<Size V> struct W {};
template<class> constexpr Size value = 0;
template<Size V> constexpr Size value<W<V>> = V;

template<class T, decltype(T{} + 0L)... Ns>
using Pack = W<(sizeof(Ns) + ... + 0)>;
template<class T> constexpr auto direct = value<Pack<T, 0, 1>>;
template<class T> constexpr auto empty = value<Pack<T>>;
template<class T, int... Vs> constexpr auto forwarded = value<Pack<T, 0, Vs...>>;
template<class T, int N> constexpr auto value_arg = value<Pack<T, 0, N>>;
template<int N> constexpr auto known_type = value<Pack<int, 0, N>>;
static_assert(direct<int> == 2 * sizeof(long));
static_assert(empty<int> == 0);
static_assert(forwarded<int, 2, 3> == 3 * sizeof(long));
static_assert(value_arg<int, 2> == 2 * sizeof(long));
static_assert(known_type<2> == 2 * sizeof(long));

template<class T, decltype(T{} + 0L) Head, decltype(Head + 0ULL)... Tail>
using Mixed = W<sizeof(Head) + (sizeof(Tail) + ... + 0)>;
template<class T> constexpr auto mixed = value<Mixed<T, 0, 1, 2>>;
template<class T> constexpr auto mixed_empty = value<Mixed<T, 0>>;
static_assert(mixed<int> == sizeof(long) + 2 * sizeof(unsigned long long));
static_assert(mixed_empty<int> == sizeof(long));

template<class T, decltype(T{} + 0L)... Ns>
  requires (sizeof...(Ns) > 0 && ((Ns >= 0) && ...))
using Nonnegative = W<(sizeof(Ns) + ... + 0)>;
template<class T> concept Good = requires { typename Nonnegative<T, 0, 1>; };
template<class T> concept Bad = requires { typename Nonnegative<T, 0, -1>; };
template<class T> concept Vacuous = requires { typename Nonnegative<T>; };
template<class T> constexpr auto constrained = value<Nonnegative<T, 0, 1>>;
static_assert(Good<int> && !Bad<int> && !Vacuous<int>);
static_assert(constrained<int> == 2 * sizeof(long));

template<class... Ts> struct Heterogeneous {
  template<Ts... Ns> using Pack = W<(sizeof(Ns) + ... + 0)>;
};
template<class T>
constexpr auto heterogeneous = value<typename Heterogeneous<T, long>::template Pack<1, 2>>;
static_assert(heterogeneous<int> == sizeof(int) + sizeof(long));
template<int N> constexpr auto expanded = value<Heterogeneous<int, long>::Pack<1, N>>;
static_assert(expanded<2> == sizeof(int) + sizeof(long));

struct Tiny { static constexpr signed char value = 0; };
template<class T, decltype(T::value)... Ns>
using Narrow = W<(sizeof(Ns) + ... + 0)>;
template<int N> concept Narrowable = requires { typename Narrow<Tiny, 0, N>; };
static_assert(Narrowable<3> && !Narrowable<1000>);
