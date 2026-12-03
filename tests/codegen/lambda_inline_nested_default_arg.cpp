// The inner lambda has its own numbering context in the outer lambda's
// call operator, whose enclosing name must be numbered too.
template<class F> constexpr int call(F f) { return f(); }
template<class T> constexpr int f(T v, int x = call([] { return call([] { return 8; }); })) {
  return x + v;
}
int use() { return f(1); }
