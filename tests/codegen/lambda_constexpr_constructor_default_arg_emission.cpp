// [dcl.fct.default]/5, [temp.inst]/5, Itanium C++ ABI §5.1.8 (WP-3984).
// The deduced constexpr constructor reserves the default lambda's
// anonymous-type ID before the later constexpr function instantiation.
template<class T> struct C {
  int value;
  constexpr C(T t) : value(t()) {}
};
int f(int x = C{[] { return 1; }}.value) { return x; }

template<class T> constexpr int g(T t) { return t(); }
int h(int x = g([] { return 2; })) { return x; }
int use() { return h() + f(); }
