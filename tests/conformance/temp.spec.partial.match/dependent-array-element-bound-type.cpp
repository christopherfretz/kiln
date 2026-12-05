// [temp.deduct.type]/14 and /20. The array element supplies T and the
// deduced bound uses the resulting parameter type.
//@ std: c++20
//@ oracle: gcc
template<class> struct Id { static constexpr int v = 99; };
template<> struct Id<unsigned char> { static constexpr int v = 1; };
template<> struct Id<int> { static constexpr int v = 4; };
template<> struct Id<unsigned long> { static constexpr int v = 6; };
template<class X> struct S { static constexpr int v = 0; };
template<class T, T N> struct S<T[N]> {
  static constexpr int v = Id<T>::v * 10 + Id<decltype(N)>::v;
};
static_assert(S<unsigned char[3]>::v == 11);
static_assert(S<int[3]>::v == 44);
