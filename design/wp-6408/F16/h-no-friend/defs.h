struct Any { template <class T> Any(T &) {} };
inline int g(Any) { return 5; }
template <class T> int later(T &t) { return g(t); }
