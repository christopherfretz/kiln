struct Any { template <class T> constexpr Any(const T &) {} };
constexpr int g(Any) { return 5; }
template <class T> constexpr int cf(const T &t) { return g(t); }
