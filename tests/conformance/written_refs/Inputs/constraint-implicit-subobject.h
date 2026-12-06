namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };

template<class T> struct Inner { bool b = HasBar<T>; };
template<class T> struct Explicit { Inner<T> i; constexpr Explicit() {} };
template<class T> struct Implicit { Inner<T> i; };
template<class T> struct Defaulted { Inner<T> i; constexpr Defaulted() = default; };
template<class T> struct Nested { Implicit<T> i; constexpr Nested() {} };

template<class T> requires (Explicit<T>().i.b) int f(T);
template<class T> requires (Implicit<T>().i.b) int g(T);
template<class T> requires (Defaulted<T>().i.b) int h(T);
template<class T> requires (Nested<T>().i.i.b) int j(T);

#ifdef PROOF
namespace N { void bar(X); }
#endif
#ifdef WARM
constexpr int warm_subobjects = Explicit<N::X>().i.b + Implicit<N::X>().i.b +
    Defaulted<N::X>().i.b + Nested<N::X>().i.i.b;
#endif

template<class T> concept F = requires(T t) { f(t); };
template<class T> concept G = requires(T t) { g(t); };
template<class T> concept H = requires(T t) { h(t); };
template<class T> concept J = requires(T t) { j(t); };
template<class T> concept Unevaluated = requires { Explicit<T>(); Implicit<T>(); };
#ifdef PROOF
static_assert(F<N::X> && G<N::X> && H<N::X> && J<N::X>);
#else
static_assert(!F<N::X> && !G<N::X> && !H<N::X> && !J<N::X>);
#endif

template<class T> struct StableInner { bool b = true; };
template<class T> struct StableOuter { StableInner<T> i; constexpr StableOuter() {} };
template<class T> concept Stable = StableOuter<T>().i.b;
static_assert(Stable<N::X> && Unevaluated<N::X>);
