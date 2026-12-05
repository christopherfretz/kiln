// [temp.arg.nontype], [temp.constr.normal], WP-4540: a default's
// argument can be lookup-free while the parameter's type needs ADL.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-default-nttp-type-coverage.refs

struct Base {};
long g(...);
template<class T> constexpr T mk() { return {}; }
constexpr int h(Base) { return 0; }
namespace n {
struct A : Base {};
#ifdef RENAME
int renamed(Base);
#else
int g(Base);
#endif
}

template<class T, decltype(g(mk<T>())) N = 0>
concept CDf = sizeof(N) == sizeof(int);
template<class T, decltype(g(mk<T>())) N = sizeof(T)>
concept CSize = sizeof(N) == sizeof(int);
template<class T, decltype(g(mk<T>())) N = h(mk<T>())>
concept CKey = sizeof(N) == sizeof(int);
template<class T, decltype(g(mk<T>())) N = 0>
struct SDf { static constexpr unsigned v = sizeof(N); };
template<class T, decltype(g(mk<T>())) N = sizeof(T)>
constexpr unsigned vd = sizeof(N);
template<class T, decltype(g(mk<T>())) N = 0>
using ADf = decltype(N);

template<class T> concept KDf = CDf<T>;
template<class T> concept KSize = CSize<T>;
template<class T> concept KKey = CKey<T>;
template<class T> concept KSDf = SDf<T>::v == sizeof(int);
template<class T> concept KVD = vd<T> == sizeof(int);
template<class T> concept KADf = sizeof(ADf<T>) == sizeof(int);
template<class T> concept RCDf = requires { requires CDf<T>; };
template<class T> concept RSDf = requires { requires (SDf<T>::v == sizeof(int)); };

#ifdef RENAME
static_assert(!KDf<n::A> && !KSize<n::A> && !KKey<n::A>);
static_assert(!KSDf<n::A> && !KVD<n::A> && !KADf<n::A>);
static_assert(!RCDf<n::A> && !RSDf<n::A>);
#else
static_assert(KDf<n::A> && KSize<n::A> && KKey<n::A>);
static_assert(KSDf<n::A> && KVD<n::A> && KADf<n::A>);
static_assert(RCDf<n::A> && RSDf<n::A>);
#endif
