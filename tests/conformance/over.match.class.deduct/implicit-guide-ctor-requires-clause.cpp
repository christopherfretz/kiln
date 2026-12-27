// [over.match.class.deduct]/1.1: the guide of a constructor has its trailing
// requires-clause; clang 19 leaves it out and selects the guide (n == 1).
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang>=22
struct Y {};
template<class T> struct G { G(T, int) requires (false) {} G(...) {} static constexpr int n = sizeof(T); };
template<class T> G(T, long) -> G<char[7]>;
G g{Y(), 1};
static_assert(decltype(g)::n == 7);
