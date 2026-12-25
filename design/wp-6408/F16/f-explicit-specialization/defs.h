template <class T> struct Inc { static constexpr int v = 5; };
template <class T> int later(T &) { return Inc<T>::v; }
