// WP-4563. Check each substituted parameter type in an expanded pack.
//@ expect: compile-ok
//@ std: c++20

template<auto...> struct Values {};
template<class...> struct Types {};
template<class T, class A> struct Group { static constexpr bool value = false; };
template<class... Ts, decltype(Ts{} + 0)... Ns>
struct Group<Types<Ts...>, Values<Ns...>> { static constexpr bool value = true; };
static_assert(Group<Types<int, long>, Values<1, 2L>>::value);
static_assert(!Group<Types<int, long>, Values<1, 2>>::value);
static_assert(Group<Types<>, Values<>>::value);
