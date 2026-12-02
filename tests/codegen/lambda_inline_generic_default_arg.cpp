// The numbered closure name includes the generic call operator's signature.
template<class T> constexpr int f(T v, int x = [](auto n) { return n + 1; }(8)) {
  return x + v;
}
int use() { return f(1); }
