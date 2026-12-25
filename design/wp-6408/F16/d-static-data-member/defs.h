struct Any { template <class T> Any(T &) {} };
inline int g(Any) { return 5; }
template <class T> int C<T>::v = g(obj<T>);
