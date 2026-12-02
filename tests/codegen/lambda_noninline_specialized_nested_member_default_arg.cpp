// The same numbering applies to a member of a nested class.
template<class F> constexpr int call(F f) { return f(); }
template<class T> struct C {
  struct I { int f(int x = call([] { return 1; })); };
};
template<> int C<int>::I::f(int x) { return x + call([] { return 10; }); }
int use() { return C<int>::I{}.f(); }
