template<class... T> constexpr int g(T... ts) { return (ts + ... + 0); }
template<class... T> int e(T... ts) {
  return g([](auto x) { return x + (int)sizeof(T); }(ts)...);
}
int u() { return e(1, 2); }
