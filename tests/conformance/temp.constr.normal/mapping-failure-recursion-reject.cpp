// [temp.constr.normal]/1.4: the argument of `N1` asks for the normal form it
// is part of, and that inner run meets the invalid argument of `N2`. The
// error is printed once, not by the inner run and again by the outer one
// (WP-5802).
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang>=22
//@ diag: 17:58 error "no type named 'nope' in 'Z'"
struct Z { static constexpr bool v = true; };
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
template <class X> auto p(X x, int) -> decltype(q(x, 1), char{});
template <class X> long p(X, long);
template <class X> struct H { static constexpr int n = sizeof(p(X{}, 1)); using x = char[n]; };
template <class A, class T> concept N1 = Any<typename H<A>::x>;
template <class A, class T> concept N2 = Any<typename A::nope>;
template <class T> requires Ok<T> constexpr int q(T, int) { return 1; }
template <class T> requires (Ok<T> && (V<T> || N1<Z, T> || N2<Z, T>)) constexpr int q(T, int) { return 2; }
int i = q(Z{}, 1);
