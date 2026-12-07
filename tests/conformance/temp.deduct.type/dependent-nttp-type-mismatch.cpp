// [temp.deduct.type]/20 (WP-4546): a deduced template-id argument
// must have the non-type parameter's type after substitution.
//@ expect: compile-ok
//@ std: c++20

template<int N> struct W {};
template<long N> struct LW {};

template<class T, decltype(T{} + 0L) N> char fd(W<N>, T);
template<class T> concept F2 = requires { fd(W<0>{}, T{}); };
static_assert(!F2<int>);

template<class T, decltype(T{} + 0) N> char match(W<N>, T);
template<class T> concept Good = requires { match(W<0>{}, T{}); };
static_assert(Good<int>);
static_assert(Good<short>);
static_assert(!Good<long>);

template<class T, decltype(T{} + 0L) N> char long_match(LW<N>, T);
template<class T> concept LongGood = requires { long_match(LW<0>{}, T{}); };
static_assert(LongGood<int>);

template<class T, auto N> auto from_auto(W<N>, T) -> decltype(N);
template<class T, decltype(auto) N> auto from_decltype_auto(W<N>, T) -> decltype(N);
static_assert(__is_same(decltype(from_auto(W<0>{}, 0L)), int));
static_assert(__is_same(decltype(from_decltype_auto(W<0>{}, 0L)), int));

// Explicit arguments and bounds can still convert to the parameter type.
static_assert(__is_same(decltype(fd<int, 0L>(W<0>{}, 0)), char));
template<class T, decltype(T{} + 0L) N> char bound(int (&)[N], T);
template<class T> concept Bound = requires(int (&a)[1]) { bound(a, T{}); };
static_assert(Bound<int>);

template<int... N> struct Ws {};
template<class T, decltype(T{} + 0)... N> char pack(Ws<N...>, T);
template<class T> concept Pack = requires { pack(Ws<0, 1>{}, T{}); };
static_assert(Pack<int>);
static_assert(!Pack<long>);

template<auto... N> struct Values {};
template<class... Ts> struct Types {};
template<class... Ts, Ts... N> char elements(Values<N...>, Types<Ts...>);
template<class T> concept Elements = requires { elements(Values<0>{}, Types<T>{}); };
static_assert(Elements<int>);
static_assert(!Elements<long>);
template<class... Ts> concept Mixed = requires { elements(Values<0, 1L>{}, Types<Ts...>{}); };
static_assert(Mixed<int, long>);
static_assert(!Mixed<long, int>);
