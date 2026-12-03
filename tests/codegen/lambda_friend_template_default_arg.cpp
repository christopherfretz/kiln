// The in-class friend definitions give each default its own numbering.
template<class F> constexpr int call(F f) { return f(); }
struct S {
  template<class T> friend int ft(T, S, int x = call([] { return 2; })) {
    return x * 100 + call([] { return 20; });
  }
};
template<class U> struct R {
  template<class T> friend int fr(T, R, int x = call([] { return 3; })) {
    return x * 100 + call([] { return 30; });
  }
};
int use() { return ft(1, S{}) + fr(1, R<int>{}); }
