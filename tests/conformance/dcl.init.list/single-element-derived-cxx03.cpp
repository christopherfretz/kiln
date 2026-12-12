// [dcl.init.aggr]/2 (C++03 8.5.1/2): before C++11 a braced list
// initializes an aggregate's members, even from a single element of the
// aggregate's class or of a class derived from it: the element initializes
// `d` and is rejected. Taking the element as the whole object is C++11's
// [dcl.init.list]/3.2 (DR1467; clang `TryListInitialization`), so neither
// a not yet instantiated `D<long>`, an instantiated `D<int>`, a plain
// derived class nor `Meta` itself is taken (WP-5056). As clang 19 and 22
// and GCC. single-element-derived-cxx11.cpp is the C++11 counterpart.
//@ expect: compile-fail
//@ std: c++03
//@ strict-diags
//@ diag: 22:11 error "no viable conversion from 'D<long>' to 'int'"
//@ diag: 23:12 error "no viable conversion from 'E' to 'int'"
//@ diag: 24:12 error "no viable conversion from 'Meta' to 'int'"
//@ diag: 27:12 error "no viable conversion from 'D<int>' to 'int'"
struct Meta { int d; };
template <class T> struct D : Meta {};
struct E : Meta {};
extern D<long> x;
extern E e;
extern Meta mm;
Meta m = {x};
Meta m1 = {e};
Meta m2 = {mm};
typedef char force[sizeof(D<int>)];
extern D<int> y;
Meta m3 = {y};
