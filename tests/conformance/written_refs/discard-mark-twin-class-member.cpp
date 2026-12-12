// Memo twin through a class (spec/ast.md §18.14.14): `Box<Str>` is completed
// inside the discarded trial; the later use reaches `is_convertible<Str,
// Meta>` only by reading `Box<Str>::ok`, a use of the completed class. Both
// orders: `Str` with the trial first, `Meta2` with the use first.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-twin-class-member.refs
#include "Inputs/discard_mark.h"
using namespace dm;
struct Meta2 {};
template <class T> struct Box { static constexpr bool ok = is_convertible<T, Meta>::value; };
template <class T, class = enable_if_t<Box<T>::ok>> void h(T, int) {}
void h(...) {}
void trial_first() { h(Str("a"), 0); }
bool use_after = Box<Str>::ok;
bool use_before = Box<Meta2>::ok;
void trial_after() { h(Meta2(), 0); }
