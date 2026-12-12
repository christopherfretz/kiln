// Extent accounting (WP-5026 r2, H7 for variable templates): a read of a
// variable template specialization gets the class-template accounting of
// partial selection. When an attempt key (accepted or failed) has a miss, a
// DefaultArg, BaseClause, Satisfaction, PartialMatch or NttpType reader
// charges, for the accepted partial (`D<int>`) and for the primary after a
// failed attempt (`D<long>`), as the class analogue in extent-partial.cpp
// does; an Alias reader carries attempt edges to the attempt keys instead
// (WP-4649). A selection whose attempt keys are complete stays complete
// (controls).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-partial.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class T> T &&declval() noexcept;
void probe(int) noexcept;
void probe(long);
template <class T> struct Inner {
  template <class U = T> Inner() noexcept(noexcept(probe(declval<U>())));
};
template <class T> struct W { Inner<T> m; };
template <bool B, class T> struct EI {};
template <class T> struct EI<true, T> { using type = T; };

template <class T, class = void> constexpr bool vs = false;
template <class T> constexpr bool vs<T, typename EI<noexcept(W<T>()), void>::type> = true;
template <class T> using A = IC<bool, vs<T>>;
template <class T, bool V = vs<T>> struct D : IC<bool, V> {};
template <class T> struct Bc : IC<bool, vs<T>> {};
template <class T> concept C = vs<T>;
template <class T, class = void> struct P : IC<int, 0> {};
template <class T> struct P<T, typename EI<vs<T>, void>::type> : IC<int, 1> {};
template <class T, decltype(IC<bool, vs<T>>{}) X = {}> struct N {
  static constexpr bool value = decltype(X)::value;
};

// Controls: the partial's condition is pure, its attempt keys are complete.
template <class T, class = void> constexpr bool vp = false;
template <class T> constexpr bool vp<T, typename EI<sizeof(T) == sizeof(int), void>::type> = true;
template <class T> using AP = IC<bool, vp<T>>;
template <class T, bool V = vp<T>> struct DP : IC<bool, V> {};
template <class T> concept CP = vp<T>;

static_assert(A<int>::value && !A<long>::value && D<int>::value && !D<long>::value);
static_assert(Bc<int>::value && !Bc<long>::value && C<int> && !C<long>);
static_assert(P<int>::value == 1 && P<long>::value == 0);
static_assert(N<int>::value && !N<long>::value);
static_assert(AP<int>::value && !AP<short>::value && DP<int>::value && !DP<short>::value);
static_assert(CP<int> && !CP<short>);
