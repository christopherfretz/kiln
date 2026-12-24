template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int g(); };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return eh::g() + x.eh::g(); }
};
template struct C<int>;
