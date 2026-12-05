// [temp.deduct.type]/14 and /20. A partial specialization converts an
// array bound to its deduced parameter type. Clang accepts a type from
// another template argument here. GCC 16.1 rejects that form.
//@ std: c++20
using Byte = unsigned char;
using Size = decltype(sizeof(0));

template<class, class> struct Match { static constexpr bool matches = false; };
template<class T, T N> struct Match<int[N], T> {
  static constexpr bool matches = true;
  using Bound = decltype(N);
};
static_assert(__is_same(Match<int[3], Byte>::Bound, Byte));
static_assert(__is_same(Match<int[1], bool>::Bound, bool));
static_assert(__is_same(Match<int[3], Size>::Bound, Size));
static_assert(!Match<int[300], Byte>::matches);
static_assert(!Match<int[2], bool>::matches);
static_assert(!Match<int[3], int*>::matches);

template<class, class> constexpr bool var = false;
template<class T, T N> constexpr bool var<int[N], T> = __is_same(decltype(N), T);
static_assert(var<int[3], Byte>);

template<class...> struct Pack;
template<class... Ts, Ts... Ns> struct Pack<Ts[Ns]...> {
  template<class... Us> static constexpr bool matches = (__is_same(Us, decltype(Ns)) && ...);
};
static_assert(Pack<Byte[3], int[4]>::matches<Byte, int>);

template<class, class...> struct SameTypePack;
template<class T, T... Ns> struct SameTypePack<T, int[Ns]...> {
  static constexpr bool matches = (__is_same(T, decltype(Ns)) && ...);
};
static_assert(SameTypePack<Byte, int[3], int[4]>::matches);
