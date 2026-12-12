// Memo twin through the alias memo (spec/ast.md §18.14.14): the discarded
// candidate substitutes `pick_t<T>`; live code names the same alias. Both
// orders (`Str`: trial first, `Meta`: live use first). The alias key is not
// marked.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-alias.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct Pick { using type = T; };
template <class T> using pick_t = typename Pick<T>::type;
template <class T> void h(T, pick_t<T> *) {}
void h(...) {}
void trial_first() { h(Str("a"), 1); }
using after_t = pick_t<Str>;
using before_t = pick_t<Meta>;
void trial_after() { h(Meta{}, 1); }
