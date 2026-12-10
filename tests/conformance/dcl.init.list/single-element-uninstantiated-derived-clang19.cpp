// [dcl.init.list]/3.2 as clang 19 applies DR1467 to every class
// (dr1467-single-element-clang19.cpp): a non-aggregate initialized from a
// list holding one element of a derived class is initialized from that
// element, before the initializer-list constructors. Whether the element's
// class is derived depends on its completeness, so a class template
// specialization not instantiated yet is instantiated then: `D<long>` here,
// `D<int>` beforehand, both copy `Meta` and never call the deleted
// initializer-list constructor (WP-5056).
//@ expect: compile-ok
//@ requires: clang<22
//@ strict-diags
// clang 20+ (CWG2137) takes the initializer-list constructor for a
// non-aggregate.
#include "Inputs/initializer_list.h"
struct Meta {
  Meta(std::initializer_list<int>) = delete;
  Meta(const Meta &);
};
template <class T> struct D : Meta { operator int() const; };

extern D<long> x;
void f() { Meta a{x}; Meta b = {x}; }

using force = decltype(sizeof(D<int>));
extern D<int> y;
void g() { Meta a{y}; Meta b = {y}; }
