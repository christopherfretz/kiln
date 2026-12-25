template <class T> struct Inc;
template <class T> int later(T &) { return Inc<T>::v; }
