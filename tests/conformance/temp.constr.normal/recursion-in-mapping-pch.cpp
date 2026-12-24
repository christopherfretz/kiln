// [temp.constr.normal]/1.4: the normal forms and the classes made while they
// were formed inside themselves, kept in a precompiled header: the same
// answers after it (WP-5802).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 22 rejects ("no type named 'x'", or the instantiation depth limit); clang 19 is checked in recursion-in-mapping-clang19.cpp
//@ pch: Inputs/recursion-in-mapping.h
static_assert(both_constrained::q(both_constrained::Z{}, 1) == 2);
static_assert(both_constrained::H<both_constrained::Z>::n == 1);
static_assert(one_unconstrained::q(one_unconstrained::Z{}, 1) == 2);
static_assert(one_unconstrained::H<one_unconstrained::Z>::n == 1);
static_assert(named_by_both::q(named_by_both::Z{}, 1) == 3);
static_assert(inside_the_concept::q(inside_the_concept::Z{}, 1) == 2);
// Another class: the kept answers are asked again.
struct Y : both_constrained::Z {};
static_assert(both_constrained::q(Y{}, 1) == 2);
static_assert(both_constrained::H<Y>::n == 1);
struct Y2 : inside_the_concept::Z {};
static_assert(inside_the_concept::H<Y2>::n == 1);
