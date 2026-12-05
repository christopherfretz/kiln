// WP-4246 ([temp.spec.partial.match]/2): type roots preserve the names
// resolved in dependent non-type parameter types.
//@ written-refs: subst-partial-root-nttp.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20

struct A { static constexpr int k = 0; };
struct B { static constexpr short k = 0; };
struct NoK {};
template<class, auto> struct PP { static constexpr bool hit = false; };
template<class T, decltype(T::k) P> struct PP<T*, P> { static constexpr bool hit = true; };
static_assert(PP<A*, 1>::hit);
static_assert(PP<B*, short{2}>::hit);
static_assert(!PP<NoK*, 1>::hit);

template<class, auto, auto, auto> constexpr bool mixed = false;
template<class T, int N, decltype(T::k) P, auto Q>
constexpr bool mixed<T*, N, P, Q> = true;
static_assert(mixed<A*, 0, 1, true>);

template<class...> struct Types {};
template<class, auto...> struct Pack;
template<class... Ts, decltype(Ts::k)... Ps>
struct Pack<Types<Ts...>, Ps...> { static constexpr int size = sizeof...(Ps); };
static_assert(Pack<Types<A, B>, 1, short{2}>::size == 2);
static_assert(Pack<Types<>>::size == 0);
