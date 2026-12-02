// The default and body use distinct internal names in one function.
template<class F> constexpr int call(F f) { return f(); }
template<class T> struct C { int f(int x = call([] { return 1; })); };
template<> int C<int>::f(int x) { return x + call([] { return 10; }); }
int use() { return C<int>{}.f(); }
