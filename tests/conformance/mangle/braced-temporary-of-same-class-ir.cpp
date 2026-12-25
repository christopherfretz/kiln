// [temp.over.link]/5: a `Y{y}` of the class `Y` itself in a signature is
// encoded with its type, `tl1Y...E`, not as the bare list `il...E` (WP-5987:
// at -fclang-compat=19 the use in the instantiated signature was the bare
// list). The symbols are those of clang 19 and 22.
//@ expect: ir
//@ std: c++20
struct Y { Y() = default; Y(int) {} };
template <class T, class D> T f(const D &);
template <class T> auto k1(T, Y y) -> decltype(f<T>(Y{y})) { return 1; }
template <class T> auto k2(T, Y y) -> decltype(f<T>(Y{static_cast<Y &&>(y)})) { return 1; }
template <class T> auto k3(T, Y y) -> decltype(f<T>(Y(y))) { return 1; }
int use() { return k1(0, Y{}) + k2(0, Y{}) + k3(0, Y{}); }
