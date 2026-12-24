template <class T> concept A1 = sizeof(bv<T *>) > 2;
template <class T> concept A2 = sizeof(bv<T *>) > 3;
template <class T> concept N1 = sizeof(nv<T *>) > 2;
template <class T> concept N2 = sizeof(nv<T *>) > 3;
static_assert(!A1<short> && !A2<short> && !N1<short> && !N2<short> && !H1<short>);
static_assert(A1<int> && A2<int>);
