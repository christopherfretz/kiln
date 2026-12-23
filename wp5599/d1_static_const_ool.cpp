template<class T> struct S { static const int k; };
template<class T> const int S<T>::k = 5;
decltype(char{S<int>::k}) c='x';
