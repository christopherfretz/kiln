// Memo twin through the satisfaction cache (spec/ast.md §18.14.14): the
// discarded candidate's constraint `Conv<T>` is checked again from live code.
// Both orders (`Str`: trial first, `Meta2`: live check first). The concept-id
// key `sat:Conv<...>` is not marked; `h`'s own satisfaction key, which only
// the trials form, is.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-satisfaction.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> concept Conv = is_convertible<T, int>::value;
template <class T> requires Conv<T> void h(T) {}
void h(...) {}
struct Meta2 {};
void trial_first() { h(Str("a")); }
static_assert(!Conv<Str>);
static_assert(!Conv<Meta2>);
void trial_after() { h(Meta2()); }
