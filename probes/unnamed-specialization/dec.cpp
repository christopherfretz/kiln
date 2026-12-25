struct X { int v; };
template <class T> struct Q { };
#ifdef S
template <> struct Q<X> { int y; };
#endif
template <class T> auto A(T *) -> int (*)[__is_empty(Q<T>) ? 1 : 2];
template <class T> using Z = decltype(A((T *)nullptr));
using R = Z<X>;
static_assert(sizeof(*(R)nullptr) == (
#ifdef S
8
#else
4
#endif
));
