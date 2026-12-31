// [class.member.lookup]
//@ expect: compile-fail
// Clang repeats the ambiguity and also diagnoses the recovered type.
//@ requires: clang>=22
//@ diag: 12:23 error "member 'V' found in multiple base classes of different types"
//@ diag: 9:49 note "member found by ambiguous name lookup"
//@ diag: 10:49 note "member found by ambiguous name lookup"

struct L { template<class> static constexpr int V = 1; };
struct R { template<class> static constexpr int V = 2; };
template<template<class> auto X> struct Use {};
struct D : L, R { Use<V> u; };
