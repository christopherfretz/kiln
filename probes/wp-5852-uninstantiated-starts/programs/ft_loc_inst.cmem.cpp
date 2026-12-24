int e();
template <class T> struct X { static int m; };
template <class T> int X<T>::m = e();
template <class T> int v = e();
template <class T> struct CX { static const int m; };
template <class T> const int CX<T>::m = e();
template <class T> struct IN { static inline int m = e(); };
template <class T> int g() { return X<T>::m; }
template <class U> int t() { struct Q { int s() { return CX<int>::m; } }; return 0; } int z = t<int>();
