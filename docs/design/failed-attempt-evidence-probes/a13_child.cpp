// A partial match that fails inside a child alias substitution.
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
template<class T, class = void> struct S { static constexpr int v = 0; };
template<class T> struct S<T, En<T::ok>> { static constexpr int v = 1; };
static_assert(S<X>::v == 0);
