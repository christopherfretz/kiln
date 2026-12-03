template <class T> struct O {
  template <class U> struct I { int g() { return 0; } };
template <> struct I<int> { template <class U2> struct J {}; };
};
template <> template <> struct O<char>::I<short> { int k() { return 50; } };
