// [temp.inst]/3: enumerations that name themselves in their lists, one
// instantiated in the precompiled header and the rest by its user. WP-5944.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ pch: Inputs/enum-names-itself-pch.h
static_assert(A<short>::Y == 6 && A<short>::Z == 7);
static_assert(A<int>::Y == 8 && A<int>::Z == 7);
static_assert(f<int>() == 808);
