#include "p5-requirement-copy-two-units.h"
template <class T> int h(typename M<Y>::template A<T> *) { return 1; }
template <class T> int one(typename M<Y>::template A<T> *);
template <class O> struct Mem {
  static constexpr int s = sizeof(O);
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires s == 1; }>;
};
template <class T> int m(typename Mem<Y>::template A<T> *) { return 1; }
inline int from_mem() { return m<Z>((V<true> *)nullptr); }
inline int from_y() { return h<Z>((V<true> *)nullptr); }
