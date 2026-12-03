// [temp.expl.spec]/12: inlining belongs to the specialization. With no
// callers in this TU the non-inline specializations still define symbols.
#include "Inputs/specialization-inline.h"

int destroyed;
template <> C<int>::C(int x) : v(x + 10) {}
template <> C<int>::~C() { destroyed = v; }
template <> C<int>::operator int() const { return v + 100; }
template <> void C<int>::f() { ++v; }

template <class T> struct First {
  inline First(int) {}
  inline ~First() {}
  inline operator int() const { return 0; }
  inline void f() {}
};

template <> First<int>::First(int) {}
template <> First<int>::~First() {}
template <> First<int>::operator int() const { return 1; }
template <> void First<int>::f() {}

template <> inline First<long>::First(int) {}
template <> inline First<long>::~First() {}
template <> inline First<long>::operator int() const { return 2; }
template <> inline void First<long>::f() {}

template <> inline First<char>::First(int);
template <> inline First<char>::~First();
template <> inline First<char>::operator int() const;
template <> inline void First<char>::f();
template <> First<char>::First(int) {}
template <> First<char>::~First() {}
template <> First<char>::operator int() const { return 3; }
template <> void First<char>::f() {}
