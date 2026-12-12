// Memo twin through a variable template's initializer (spec/ast.md
// §18.14.13): the discarded candidate reads `conv_v<T>`; live code reads it
// too. Both orders (`Str`: trial first, `Meta`: live use first). An
// initializer's keys are live in any case (§18.14.13 limit 1); pinned.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-var-template.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> constexpr bool conv_v = is_convertible<T, int>::value;
template <class T, class = enable_if_t<conv_v<T>>> void h(T) {}
void h(...) {}
void trial_first() { h(Str("a")); }
bool after = conv_v<Str>;
bool before = conv_v<Meta>;
void trial_after() { h(Meta{}); }
