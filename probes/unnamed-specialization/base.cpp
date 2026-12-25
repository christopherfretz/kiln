struct X { int v; };
template <class T> struct Q { };
#ifdef S
template <> struct Q<X> { int y; };
#endif
template <bool b> struct B { char c[b ? 1 : 2]; }; template <class T> struct A : B<__is_empty(Q<T>)> { };
template <class T> using Z = A<T>;
using R = Z<X>;
static_assert(sizeof(R) == sizeof(int) / 4 * (
#ifdef S
2
#else
1
#endif
));
