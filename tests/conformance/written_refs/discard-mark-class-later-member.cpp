// A class instantiated in a discarded trial whose member is used later from a
// viable path, and the reverse order (spec/ast.md §18.14.14): `Info<Str>` and
// `Info<Meta>`'s base-clause keys (`is_convertible<Str, Meta>`,
// `is_convertible<Meta, Meta>`) are not marked.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-class-later-member.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct Info : is_convertible<T, Meta> { static constexpr int n = 1; };
template <class T, class = enable_if_t<Info<T>::n == 2>> void h(T) {}
void h(...) {}
void trial_first() { h(Str("a")); }
int later = Info<Str>::n;
int earlier = Info<Meta>::n;
void trial_after() { h(Meta{}); }
