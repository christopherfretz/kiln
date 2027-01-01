//@ xfail(kiln): WP-7005 kiln accepts both uses (a member variable template as template template argument or default is not access checked)
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 10:38 error "'V' is a private member of 'C'"
//@ diag: 9:48 note "implicitly declared private here"
//@ diag: 11:8 error "'V' is a private member of 'C'"
//@ diag: 9:48 note "implicitly declared private here"

class C { template<class> static constexpr int V = 1; };
template<template<class> auto X = C::V> struct Use {};
Use<C::V> arg;
