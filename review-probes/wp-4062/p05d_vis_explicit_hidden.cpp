template <class T> struct TV {
  void f() {}
  void g() { struct L { void m() {} }; L{}.m(); }
};
#pragma GCC visibility push(hidden)
template struct TV<int>;
#pragma GCC visibility pop
