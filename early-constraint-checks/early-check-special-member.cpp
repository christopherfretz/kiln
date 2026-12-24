struct P { int i; };
template<class T> concept C = requires(T t) { t == t; };
template<class T> struct M { int i; M() = default; M(const M &) requires C<T> = default; M(const M &) = default; ~M() requires C<T> {} ~M() = default; };
inline void use(M<P> *p) { M<P> m = *p; }
constexpr bool operator==(P, P) { return true; }
template<class T> requires C<T> struct S {}; template<class T> using A = S<T>;
extern "C" const int after = C<P> ? 11 : 10;
const int *keep[] = {&after};
#ifdef KEYS
template<class T> constexpr bool V = false; template<class T> requires C<T> constexpr bool V<T> = true; constexpr bool v = V<P>;
#endif
