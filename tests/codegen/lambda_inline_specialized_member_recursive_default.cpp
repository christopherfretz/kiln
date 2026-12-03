// A call inside the definition shares numbering with its body.
template<class F> constexpr int call(F f) { return f(); }
template<class T> struct C { int f(int x = call([] { return 1; })); };
template<> inline int C<int>::f(int x) {
  if (x > 1)
    return f();
  return x + call([] { return 10; });
}
int use() { return C<int>{}.f(2); }
