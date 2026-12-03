// After an out-of-line definition, the numbered default-argument closure
// includes the generic call operator's signature without a d_ prefix.
struct C {
  template<class T> static constexpr int f(T v, int x = [](auto n) { return n + 1; }(8));
};
template<class T> constexpr int C::f(T v, int x) {
  return x + v;
}
int use() { return C::f(1); }
