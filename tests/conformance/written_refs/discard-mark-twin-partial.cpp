// Memo twin through the partial-specialization match cache (spec/ast.md
// §18.14.14): the discarded candidate selects a partial specialization of
// `Sel` for `Sel<T *>`; live code instantiates the same specialization. Both
// orders (`Str`: trial first, `Meta`: live use first). Not marked.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-partial.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct Sel { static constexpr int v = 0; };
template <class T> struct Sel<T *> { static constexpr int v = 1; };
template <class T, class = enable_if_t<Sel<T *>::v == 2>> void h(T) {}
void h(...) {}
void trial_first() { h(Str("a")); }
int after = Sel<Str *>::v;
int before = Sel<Meta *>::v;
void trial_after() { h(Meta{}); }
