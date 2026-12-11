// A generic lambda at namespace scope with an explicit object parameter
// (spec/ast.md §18.14.11): its call operator is a template, and its body's
// non-dependent reads charge only when they are the translation unit's
// first read of that part. `prior` read `noexcept(W<long>())` first, so
// the call is complete while its value flips with `W`'s `noexcept` (known
// gap `g1`, `unaccounted=0`); `k2`, the same body without an earlier read
// of its part, charges.
//@ std: c++23
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-namespace-generic-lambdas-cxx23.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
constexpr bool prior = noexcept(W<long>());
inline auto lame = [](this auto const &) -> bool { return noexcept(W<long>()); };
template <class T> using GE = IC<bool, decltype(lame){}() && sizeof(T)>;
using g1 = GE<int>;
inline auto lamf = [](this auto const &) -> bool { return noexcept(W<short>()); };
template <class T> using KE = IC<bool, decltype(lamf){}() && sizeof(T)>;
using k2 = KE<int>;
static_assert(!g1::value && !k2::value);
