template<class T> struct S { static const int k; };
template<class T> const int S<T>::k = 5;
static_assert(sizeof(int[S<int>::k]) == 5 * sizeof(int));
