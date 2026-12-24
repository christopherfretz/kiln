int e();
template <class T> struct X { static int m; };
template <class T> int X<T>::m = e();
template <class T> int v = e();
template <class T> struct CX { static const int m; };
template <class T> const int CX<T>::m = e();
template <class T> struct IN { static inline int m = e(); };
template <class T> int g() { return X<T>::m; }
inline int k() { if constexpr (false) { [](auto) { return CX<int>::m; }; } return 0; }
