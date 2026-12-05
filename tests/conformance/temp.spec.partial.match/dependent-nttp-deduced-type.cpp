// [temp.spec.partial.match]/2 and [temp.deduct.type]/20 (WP-4563).
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 19/22 match a partial specialization despite the substituted parameter type mismatch

template<int N> struct Box {};

template<class A, class T> struct Select { static constexpr bool value = false; };
template<class T, decltype(T{} + 0L) N>
struct Select<Box<N>, T> { static constexpr bool value = true; };
static_assert(!Select<Box<0>, int>::value);

template<class A, class T> constexpr bool selected = false;
template<class T, decltype(T{} + 0L) N>
constexpr bool selected<Box<N>, T> = true;
static_assert(!selected<Box<0>, int>);

template<class A, class T> struct Match { static constexpr bool value = false; };
template<class T, T N>
struct Match<Box<N>, T> { static constexpr bool value = true; };
static_assert(Match<Box<0>, int>::value);
static_assert(!Match<Box<0>, long>::value);

template<auto...> struct Values {};
template<class T, class A> struct Group { static constexpr bool value = false; };
template<class T, decltype(T{} + 0L)... Ns>
struct Group<T, Values<Ns...>> { static constexpr bool value = true; };
static_assert(Group<int, Values<1L, 2L>>::value);
static_assert(!Group<int, Values<1L, 2>>::value);
static_assert(Group<int, Values<>>::value);

template<class T, class A> struct Array { static constexpr bool value = false; };
template<class T, decltype(T{} + 0L) N>
struct Array<T, int[N]> { static constexpr bool value = true; };
static_assert(Array<int, int[3]>::value);
