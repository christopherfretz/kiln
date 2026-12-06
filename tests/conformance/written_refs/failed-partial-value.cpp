// The variable partial fails a call lookup. The class partial fails its constraint.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-partial-value.refs

namespace n {
struct X {};
#ifdef PROOF
int pick(X);
#endif
}

template<class...> using void_t = void;
template<class T, class = void> constexpr bool result = false;
template<class T> constexpr bool result<T, void_t<decltype(pick(T{}))>> = true;

template<class T, class = void> struct C { static constexpr bool selected = false; };
template<class T> requires requires(T t) { pick(t); }
struct C<T, void> { static constexpr bool selected = true; };

template<class T> concept FromValue = result<T>;
template<class T> concept FromValueAgain = result<T>;
template<class T> concept FromConstraint = C<T>::selected;
#if defined(PROOF) && !defined(EXPECT_PRIMARY)
static_assert(FromValue<n::X> && FromValueAgain<n::X> && FromConstraint<n::X>);
#else
static_assert(!FromValue<n::X> && !FromValueAgain<n::X> && !FromConstraint<n::X>);
#endif
