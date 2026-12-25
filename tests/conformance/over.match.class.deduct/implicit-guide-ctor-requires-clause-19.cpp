// implicit-guide-ctor-requires-clause.cpp at level 19, which follows the
// standard here and not clang 19 (docs/status/deviations.md).
//@ expect: compile-ok
//@ std: c++20
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 leaves the constructor's requires-clause out of its guide
struct Y {};
template<class T> struct G { G(T, int) requires (false) {} G(...) {} static constexpr int n = sizeof(T); };
template<class T> G(T, long) -> G<char[7]>;
G g{Y(), 1};
static_assert(decltype(g)::n == 7);
