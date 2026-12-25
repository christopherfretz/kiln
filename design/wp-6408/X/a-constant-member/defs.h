struct Any { template <class T> constexpr Any(const T &) {} };
constexpr int g(Any) { return 5; }
template <class T> const int C<T>::v = g(T{});
