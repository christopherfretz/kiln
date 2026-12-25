// [temp.res.general]/4: `M<decltype(val<Always<Q>>())>::G(x)` without
// `typename`, where the alias drops its argument. clang 19, clang 22 and GCC
// take the `decltype` for dependent and select the fallback, 2, in both; so
// does kiln where `G` has a constraint. Without one it takes the class for
// `M<Y>` and selects the first overload, without a message: that value is
// wrong and is to change (WP-6581).
//@ std: c++20
//@ expect: run
//@ skip(clang): pins an answer that is to change (WP-6581)
struct Y { char c[3]; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class T> T val();
template <class O> struct M {
  template <class T> requires(sizeof(O) == 3) struct G { G(T) {} };
  template <class T> struct U { U(T) {} };
};
template <class Q> auto g(int) -> decltype(M<decltype(val<Always<Q>>())>::G(Z{}), 1) { return 1; }
template <class Q> int g(...) { return 2; }
template <class Q> auto u(int) -> decltype(M<decltype(val<Always<Q>>())>::U(Z{}), 1) { return 1; }
template <class Q> int u(...) { return 2; }
int main() { return g<char>(0) == 2 && u<char>(0) == 1 ? 0 : 1; }
