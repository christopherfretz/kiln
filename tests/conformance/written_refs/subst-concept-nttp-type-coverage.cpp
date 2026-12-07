// [temp.arg.nontype], [temp.constr.normal], WP-4540: account for lookups
// performed by an NTTP's dependent type at argument conversion.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-concept-nttp-type-coverage.refs

struct Base {};
long g(...);
template<class T> T mk();
namespace n {
struct A : Base {};
#ifdef RENAME
int renamed(Base);
#else
int g(Base);
#endif
}

namespace detail {
template<class T, class U, decltype(g(mk<T>())) N>
concept CT = sizeof(N) == sizeof(int) || sizeof(U) == 0;
template<class T, decltype(g(mk<T>())) N, class U>
concept Early = sizeof(N) == sizeof(int) || sizeof(U) == 0;
}
template<class T> concept Full = detail::CT<T, T, 0>;
template<class T> concept Hole = detail::CT<T, typename T::missing, 0>;
template<class T> concept BeforeHole = detail::Early<T, 0, typename T::missing>;

template<class T, decltype(g(mk<T>())) N> struct Class {
    static constexpr unsigned width = sizeof(N);
};
template<class T, decltype(g(mk<T>())) N> auto Fn() -> decltype(N);
template<class T> concept ClassCheck = Class<T, 0>::width == sizeof(int);
template<class T> concept FnCheck = sizeof(Fn<T, 0>()) == sizeof(int);
template<class T> concept FnAgain = sizeof(Fn<T, 0>()) == sizeof(int);

namespace detail {
template<class T, decltype(g(mk<T>())) N = 0, class U = typename T::missing>
concept DefaultBeforeHole = sizeof(N) == sizeof(int) || sizeof(U) == 0;
}
template<class T> concept DefaultHole = detail::DefaultBeforeHole<T>;

#ifdef RENAME
static_assert(!Full<n::A> && !Hole<n::A> && !BeforeHole<n::A> && !DefaultHole<n::A>);
static_assert(!ClassCheck<n::A> && !FnCheck<n::A> && !FnAgain<n::A>);
#else
static_assert(Full<n::A> && Hole<n::A> && BeforeHole<n::A> && DefaultHole<n::A>);
static_assert(ClassCheck<n::A> && FnCheck<n::A> && FnAgain<n::A>);
#endif
