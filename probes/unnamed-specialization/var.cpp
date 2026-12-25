struct X { int v; };
template <class T> struct Q { };
#ifdef S
template <> struct Q<X> { int y; };
#endif
template <class T> constexpr bool A = __is_empty(Q<T>);
template <class T> using Z = int[A<T> ? 1 : 2];
using R = Z<X>;
static_assert(sizeof(R) == (
#ifdef S
8
#else
4
#endif
));
