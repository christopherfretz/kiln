#include <initializer_list>
template <class T> int g1(T) { return 1; }
int gl(std::initializer_list<int>) { return 0; }
template <class T> struct H {
  T v;
  friend int fo(const H& h) { int (*p)(T) = &g1<T>; auto& r = g1<T>; return gl({h.v, 2}) + p(h.v) + r(h.v); }
};
H<int> hi;
int use() { return fo(hi); }
