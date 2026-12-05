// WP-4591, [temp.deduct.type]/13 and /14.
//@ expect: compile-ok
//@ std: c++20
//@ oracle: gcc

using Size = decltype(sizeof(0));

template<long N> struct A {};
template<class> struct C;
template<class T, T N> struct C<A<N>> {
  using Type = T;
};
static_assert(__is_same(C<A<2>>::Type, long));

template<class> struct S;
template<class T, T N> struct S<int[N]> {
  using Type = T;
  using ValueType = decltype(N);
};
static_assert(__is_same(S<int[42]>::Type, Size));
static_assert(__is_same(S<int[42]>::ValueType, Size));

template<class> constexpr bool selected = false;
template<class T, T N> constexpr bool selected<int[N]> =
    __is_same(T, Size) && __is_same(decltype(N), Size) && N == 42;
static_assert(selected<int[42]>);
static_assert(!selected<int>);
