// After a held error the exception specification of an implicit member that
// the same computation needs is not computed, rather than stored as
// "can throw": `Y`'s is right afterwards (nothrow-trait-put-back-run.cpp;
// WP-5832).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang diagnoses the error at the template's definition
struct Later;
template <class U> struct V { V() noexcept(sizeof(U) == 4) {} };
struct Y { V<Later> v; };
template <class U> struct Z { int k = sizeof(U); Y y; };
template <class T> int f() { return __is_nothrow_constructible(Z<Later>); }
struct Later { int i; };
static_assert(noexcept(Y()));
static_assert(noexcept(Z<Later>()));
