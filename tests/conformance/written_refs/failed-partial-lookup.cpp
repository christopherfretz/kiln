// A failed type argument stops the remaining argument substitutions.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-lookup.refs

template<class...> using void_t = void;
struct X {
  using other = int;
#ifdef PROOF
  using type = int;
#endif
  using later = long;
};

template<class T, class = void, class = void>
struct S { static constexpr bool selected = false; };
template<class T>
struct S<T, void_t<typename T::other, typename T::type>,
            void_t<typename T::later>> { static constexpr bool selected = true; };

template<class T> concept Selects = S<T>::selected;
template<class T> concept SelectsAgain = S<T>::selected;
#if defined(PROOF) && !defined(EXPECT_PRIMARY)
static_assert(Selects<X> && SelectsAgain<X>);
#else
static_assert(!Selects<X> && !SelectsAgain<X>);
#endif
