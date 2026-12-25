struct Any { template <class T> constexpr Any(const T &) {} };
constexpr int g(Any) { return 5; }
template <class T> struct Inc { static int f(int v = g(T{})) { return v; } };
