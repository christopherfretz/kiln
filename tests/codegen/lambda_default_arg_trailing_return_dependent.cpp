// WP-4060: the local name encloses h's encoding in another prototype.
template<class F> constexpr int call(F f) { return f(); }
template<class T>
constexpr auto h(T v, int x = call([] { return 3; }))
    -> decltype(v + call([] { return 4; })) {
  return v + x;
}
int u() { return h(1); }
