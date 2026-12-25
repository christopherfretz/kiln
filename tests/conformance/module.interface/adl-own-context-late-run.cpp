// [temp.point]/7: the module's unit requires a specialization of a template that
// it does not define. The importer defines it, so what the definition requires,
// a template of the module here, finds the importer's functions (WP-6408).
// Another unit has the explicit instantiation ([temp.pre]/10).
//@ expect: run
//@ std: c++20
//@ module: aocl=Inputs/adl-own-context-late.cppm
//@ unit: Inputs/adl-own-context-late-instance.cpp
#include "Inputs/adl-own-context-late.h"
import aocl;
inline int g(Q &) { return 4; }
template <class T> int later(T &t) { return step(t); }

int main() { return in() == 4 ? 0 : 1; }
