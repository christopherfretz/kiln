// [temp.inst]/3, [module.import]/7: enumerations that name themselves in
// their lists, instantiated by the importer of their templates. WP-5944.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ module: enum_self=Inputs/enum-names-itself.cppm
import enum_self;
static_assert(A<short>::Y == 6 && A<short>::Z == 7);
static_assert(A<int>::Y == 8 && A<int>::Z == 7);
static_assert(f<int>() == 808);
