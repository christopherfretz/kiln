// [dcl.init.list]/3.2 (C++11, DR1467): an aggregate initialized from a
// braced list holding one element of its class or of a class derived from
// it is initialized from that element, whether the derived class template
// specialization was instantiated before (`D<int>`) or not (`D<long>`)
// (WP-5056). single-element-derived-cxx03.cpp: C++03 rejects these. As
// clang 19 and 22.
//@ expect: compile-ok
//@ std: c++11
//@ strict-diags
struct Meta { int d; };
template <class T> struct D : Meta {};
struct E : Meta {};
extern D<long> x;
extern E e;
extern Meta mm;
Meta m = {x};
Meta m1 = {e};
Meta m2 = {mm};
Meta m4{x};
typedef char force[sizeof(D<int>)];
extern D<int> y;
Meta m3 = {y};
char take(Meta);
int take(...);
static_assert(sizeof(take({x})) == 1, "");
static_assert(sizeof(take({y})) == 1, "");
