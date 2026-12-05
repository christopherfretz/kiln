namespace N { struct X {}; }
template<class T> concept HasBar = requires(T t) { bar(t); };
template<class T> struct Tr { static constexpr bool value = HasBar<T>; };
template<class T> struct S {
  struct In { static constexpr bool v = HasBar<T>; };
  int d() const requires (In::v) { return 0; }
  template<class V = int> int dt() const requires (In::v) { return 0; }
  int t() const requires (Tr<T>::value) { return 0; }
};
template<class T> requires (Tr<T>::value) int ft(T) { return 0; }
#ifdef PROOF
namespace N { void bar(X); }
#endif
template<class U> concept D = requires(U u) { u.d(); };
template<class U> concept DT = requires(U u) { u.dt(); };
template<class U> concept T1 = requires(U u) { u.t(); };
template<class U> concept FT = requires(U u) { ft(u); };
#ifdef PROOF
static_assert(D<S<N::X>> && DT<S<N::X>> && T1<S<N::X>> && FT<N::X>);
#else
static_assert(!D<S<N::X>> && !DT<S<N::X>> && !T1<S<N::X>> && !FT<N::X>);
#endif

template<class T> struct Constant { static constexpr bool value = true; };
template<class T> concept Stable = Constant<T>::value;
static_assert(Stable<N::X>);
