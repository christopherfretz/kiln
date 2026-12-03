template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
};
template <> template <> struct O<char>::I<short> { int k() { return 50; } };
int use() { O<char>::I<short> c; return c.k(); }
