template<class... T> constexpr int g(T... ts) { return (ts + ... + 0); }
template<class... T> int e(T... ts) {
  return g([=] { return ts + 1; }()...);
}
int u() { return e(1, 2); }
