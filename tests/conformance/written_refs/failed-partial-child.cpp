// Rejection in an alias preserves the partial's reached lookup and edge.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-child.refs

template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<bool B> using En = typename enable_if<B>::type;
struct X {
#ifdef PROOF
  static constexpr bool ok = true;
#else
  static constexpr bool ok = false;
#endif
};
template<class T, class = void> struct S { static constexpr bool selected = false; };
template<class T> struct S<T, En<T::ok>> { static constexpr bool selected = true; };

template<class T> concept Selects = S<T>::selected;
#if defined(PROOF) && !defined(EXPECT_PRIMARY)
static_assert(Selects<X>);
#else
static_assert(!Selects<X>);
#endif
