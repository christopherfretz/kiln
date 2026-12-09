namespace N {
template <class T = decltype([] { return 1; })> struct A {
  int f() { return T{}(); }
};
inline int fa() { return A<>{}.f(); }
} // namespace N
