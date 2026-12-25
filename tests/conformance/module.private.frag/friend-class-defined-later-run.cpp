// [temp.point]/7: the module's unit requires specializations of templates of the
// global module that it does not define. The importer defines the templates, and
// the instantiations wait for its end; they find the friend, as the module's unit
// required them (WP-6408).
//@ expect: run
//@ std: c++20
//@ module: fcl=Inputs/friend-class-defined-later.cppm
//@ skip(clang): clang 22 refuses the calls of `g`, and with clang 19 the program does not link
#include "Inputs/friend-class-defined-later.h"
import fcl;

template <class T> int later(T &t) { return g(t); }
template <class T> int Lazy<T>::f() { return g(static_cast<T &>(make())); }
template <class T> int Lazy<T>::v = g(static_cast<T &>(make()));

int main() { return in() + later(make()) + Lazy<E>{}.f() + Lazy<E>::v == 6 ? 0 : 1; }
