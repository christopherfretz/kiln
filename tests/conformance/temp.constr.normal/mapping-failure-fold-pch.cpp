// [temp.constr.normal]/1.4 (P2963, C++26): a fold over concepts whose
// element has an invalid argument is not satisfied. It is no substitution
// failure of an enclosing template, so `p(int)` stays a candidate; the
// answer is the same each time and from a precompiled header.
//@ expect: compile-ok
//@ std: c++26
//@ pch: Inputs/mapping-failure-fold.h
static_assert(first == 11);
static_assert(p<Y>(0) * 10 + p<Y>(0) == 11);
static_assert(p<Y2>(0) * 10 + p<Y2>(0) == 11);
