namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct Tr { static constexpr bool value = HasBar<T>; };

template<bool B> struct Bv {};
template<class T, class = Bv<true>> struct P { static constexpr bool value = false; };
template<class T> struct P<T, Bv<Tr<T>::value>> { static constexpr bool value = true; };

template<bool B, class R = void> struct en {};
template<class R> struct en<true, R> { using type = R; };
template<class T, class = typename en<Tr<T>::value>::type> int f(T) { return 0; }
template<class T> constexpr bool probe() { return HasBar<T>; }
template<class T, class = typename en<probe<T>()>::type> int g(T) { return 0; }

#ifdef PROOF
namespace N { void bar(X); }
#endif
#ifdef WARM
constexpr bool earlier_partial = P<N::X>::value;
#ifdef PROOF
using EarlierDefault = decltype(f(N::X{}));
using EarlierCall = decltype(g(N::X{}));
#endif
#endif

template<class U> concept Partial = P<U>::value;
template<class U> concept DeducedDefault = requires(U u) { f(u); };
template<class U> concept EvaluatedDefault = requires(U u) { g(u); };
template<class U> concept Explicit = requires(U u) { f<U, void>(u); };

template<class T, class = Bv<Tr<T>::value>> struct Direct {};
template<class T> concept ClassDefault = __is_same(Direct<T>, Direct<T, Bv<true>>);

template<class T, class = Bv<true>> struct Fixed;
template<class T> struct Fixed<T, Bv<true>> { static constexpr bool value = true; };
template<class T> concept Stable = Fixed<T>::value;

#ifdef PROOF
static_assert(Partial<N::X> && DeducedDefault<N::X>);
static_assert(EvaluatedDefault<N::X> && ClassDefault<N::X>);
#else
static_assert(!Partial<N::X> && !DeducedDefault<N::X>);
static_assert(!EvaluatedDefault<N::X> && !ClassDefault<N::X>);
#endif
static_assert(Explicit<N::X> && Stable<N::X>);
