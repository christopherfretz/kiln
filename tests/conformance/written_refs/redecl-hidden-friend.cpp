// WP-6391 (spec/ast.md §18.16.4): a function that only friend declarations declare,
// defined, or befriended by another class, by its qualified name ([namespace.memdef]/3,
// [dcl.meaning.general]/2, [class.friend]/11): the row has one route to the friend that the
// namespace's lookup table holds and none to another hidden friend of the name. Beside it
// friends of a class template, instantiated or not, and functions that a namespace-scope
// declaration before or after the friend declares. The tests redecl-hidden-friend-*.cpp have the
// same code on the same lines and the same dump: the declarations come from a precompiled
// header, a module (replayed and from its declaration image) and a header unit.
//
//
//
//@ args: -fkiln-written-ref-keys
//@ written-refs: redecl-hidden-friend.refs
//@ std: c++20
#include "Inputs/redecl_hidden_friend.h"
void legacy::helper(Engine &e) { e.v = 7; }
void legacy::either(Engine &e, Later &l) { e.v = l.w; }
bool legacy::operator==(const Engine &a, const Engine &b) { return a.v == b.v; }
int legacy::operator""_ticks(unsigned long long n) { return int(n); }
template <class T> void legacy::each(Engine &e, T) { e.v = 1; }
void legacy::mixed(Engine &e) { e.v = 2; }
void legacy::inner(Inner &i) { i.v = 3; }
void legacy::v1::nested(Inner &i) { i.v = 4; }
void legacy::once(Plain &) {}
void legacy::own(Instantiated<int> &) {}
void legacy::joined(Plain &) {}
void legacy::pattern(Plain &) {}
void legacy::before(Plain &) {}
void legacy::after(Plain &) {}
class Friends {
  friend void legacy::helper(legacy::Engine &, int);
  friend void legacy::used(legacy::Engine &);
  friend void legacy::part(legacy::Engine &);
  friend void legacy::mixed(legacy::Engine &);
  friend void legacy::pattern(legacy::Plain &);
};
int use(legacy::Engine &e) {
  helper(e);
  return e.get();
}
