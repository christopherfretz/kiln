// [temp.constr.normal]/1.4 at level 19: a parameter mapping with an invalid
// type that no atom names is no substitution failure of an enclosing
// template, so `p(int)` stays a candidate; the answer is the same each time
// and from a precompiled header. clang 22 rejects.
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang<22
//@ pch: Inputs/mapping-failure-clang19.h
static_assert(first == 11);
static_assert(p<Y>(0) * 10 + p<Y>(0) == 11);
static_assert(p<Y2>(0) * 10 + p<Y2>(0) == 11);
