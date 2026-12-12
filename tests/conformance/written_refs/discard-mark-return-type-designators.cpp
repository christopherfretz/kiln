// Discarded-only marks name the candidate in function key form (spec/ast.md
// §18.14.13): two function templates that differ only in their return type
// are both discarded for `f(Str("x"), 0)`, and their designators differ by
// the return type the `deduce:` keys print, not only by position.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-return-type-designators.refs
#include "Inputs/discard_mark.h"
using namespace dm;
template <class T> struct A : is_convertible<T, int> {};
template <class T> struct B : is_convertible<T, long> {};
template <class T> enable_if_t<A<T>::value> f(T, int) {}
template <class T> enable_if_t<B<T>::value, int> f(T, int) { return 0; }
void f(...) {}
void a() { f(Str("x"), 0); }
