// [temp.res.general]/4: without a constraint `M<decltype(Always<Q>::n)>::X(Z{})`
// is taken for a type although `typename` is missing. The overload is to drop
// out, as with clang 19, clang 22 and GCC (WP-6539).
//@ std: c++20
//@ expect: run
//@ skip(clang): pins an answer that is to change (WP-6539)
struct Y { static constexpr int n = 1; };
struct Z {};
template <class> using Always = Y;
template <class T> struct S { static constexpr int n = 1; };
template <class T> constexpr int var = 1;
template <class O> struct M {
  template <class T> struct X { X(T) {} };
};
template <class Q> auto f(int) -> decltype(M<decltype(Always<Q>::n)>::X(Z{}), 1) { return 1; }
template <class Q> int f(...) { return 2; }
template <class Q> auto g(int) -> decltype(M<decltype(S<Always<Q>>::n)>::X(Z{}), 1) { return 1; }
template <class Q> int g(...) { return 2; }
template <class Q> auto h(int) -> decltype(M<decltype(var<Always<Q>>)>::X(Z{}), 1) { return 1; }
template <class Q> int h(...) { return 2; }
int main() { return f<Y>(0) == 1 && g<Y>(0) == 1 && h<Y>(0) == 1 ? 0 : 1; }
