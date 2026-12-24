// [temp.over.link]/5: the functions of `p5-requirement-copy-classes.cpp` in
// two units, one of which has completed every class before. Each
// specialization is one function: its static variable counts the calls of
// both units. `S<O>::v`, of a class template the alias is not in, too, and
// `S<O>` and `S<const O>` are two types.
//@ std: c++20
//@ expect: run
//@ unit: Inputs/p5-requirement-copy-classes-b.cpp
//@ requires: clang>=22
#include "Inputs/p5-requirement-copy-classes.h"
#include "Inputs/p5-requirement-copy-classes-calls.h"
int other(int), const_one();
template <class T> int one(typename X<short>::template Other<T> *) { return 1; }
int main() {
  for (int k = 0; k < forms; ++k)
    if (call(k) != 1 || other(k) != 2) return k + 1;
  return one<Z>(static_cast<V<false> *>(nullptr)) == 1 && const_one() == 2 ? 0 : 100;
}
