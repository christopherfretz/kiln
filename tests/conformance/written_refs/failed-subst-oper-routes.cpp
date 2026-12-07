// Failed overloaded operator lookups inside substitution keys carry complete
// route sets: empty when no non-member operator is found, or listing every
// non-viable ordinary and ADL operator candidate found (spec/ast.md §18.16.1).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-subst-oper-routes.refs
namespace empty_ns {
struct Empty {};
} // namespace empty_ns
namespace ops {
struct Tag {};
struct Box {};
int operator+(Box, int);
} // namespace ops
int operator-(ops::Box);
template<class T> T val();
template<class T> using Add = decltype(val<T>() + val<T>());
template<class T> using Neg = decltype(-val<T>());
template<class...> using V = void;
template<class T, class = void> struct HasAdd { static constexpr bool value = false; };
template<class T> struct HasAdd<T, V<Add<T>>> { static constexpr bool value = true; };
template<class T, class = void> struct HasNeg { static constexpr bool value = false; };
template<class T> struct HasNeg<T, V<Neg<T>>> { static constexpr bool value = true; };
static_assert(!HasAdd<empty_ns::Empty>::value);
static_assert(!HasAdd<ops::Tag>::value);
static_assert(!HasNeg<ops::Tag>::value);
