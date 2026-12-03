// Every default uses the same numbering stream as the inline function's
// body. The two lambdas in x, the one in y and the body must have distinct
// numbers despite their identical signatures.
template<class F> constexpr int call(F f) { return f(); }
template<class T> inline int f(T v, int x = call([] { return 7; }) + call([] { return 8; }),
                              int y = call([] { return 9; })) {
  return v + x + y + call([] { return 10; });
}
int use() { return f(1); }
