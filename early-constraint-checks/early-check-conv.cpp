struct P { int i; };
template<class T> concept C = requires(T t) { t == t; };
struct X { template<class T> requires C<T> operator T *(); operator P *(); };
inline P *use(X x) { return x; }
constexpr bool operator==(P, P) { return true; }
template<class T> requires C<T> struct S {}; template<class T> using A = S<T>;
extern "C" const int after = C<P> ? 11 : 10;
const int *keep[] = {&after};
#ifdef KEYS
template<class T> constexpr bool V = false; template<class T> requires C<T> constexpr bool V<T> = true; constexpr bool v = V<P>;
#endif
