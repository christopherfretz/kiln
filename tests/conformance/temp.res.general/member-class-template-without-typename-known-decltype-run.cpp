// [temp.type]/4, [temp.alias]/2: `Always<Q>` is `Y`, so
// `M<decltype(val<Always<Q>>())>` is the class `M<Y>` and its member class
// template is a type without `typename`. clang 19, clang 22 and GCC reject
// it (a row in docs/status/deviations.md).
//@ std: c++20
//@ expect: run
//@ skip(clang): takes every decltype that names a template parameter for a dependent type
struct Y { char c[3]; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class T> T val();
template <class O> struct M {
  template <class T> requires(sizeof(O) == 3) struct G {
    static constexpr int size = sizeof(O);
    G(T) {}
  };
};
template <class Q> int f() { return M<decltype(val<Always<Q>>())>::G(Z{}).size; }
int main() { return f<char>() == 3 ? 0 : 1; }
