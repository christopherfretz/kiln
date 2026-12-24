// [temp.over.link]/5, [temp.type]/1: `M<Y>::A<T>` and `M<Z>::A<T>`, whose
// requires-expression names both `M`'s parameter and `T`, are two types.
// The two units define a function template `h` over one of them each: two
// functions, with two names. One name for both links one function in the
// place of the other without a diagnostic (`from_y` returned 2, or `main`
// saw 1).
//@ std: c++20
//@ expect: run
//@ unit: Inputs/p5-requirement-copy-two-units-b.cpp
//@ requires: clang>=22
#include "Inputs/p5-requirement-copy-two-units.h"
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
int from_y();
int main() { return from_y() * 10 + h<Z>((V<false> *)nullptr) == 12 ? 0 : 1; }
