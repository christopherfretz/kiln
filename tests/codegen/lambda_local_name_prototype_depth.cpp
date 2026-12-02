// WP-4060: each enclosing prototype contributes one level in the local
// name. The original function encoding has no extra level.
template<class F> constexpr int call(F f) { return f(); }
template<class T>
auto plain(T v) -> decltype(v + 1) {
  return v + call([] { return 4; });
}
template<class T>
auto nested(T v, auto (*)(T w) -> decltype(v + w)) -> decltype(v + 1) {
  return v + call([] { return 8; });
}
int u() { return plain(1) + nested(2, (int (*)(int))nullptr); }
