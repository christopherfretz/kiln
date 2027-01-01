// [temp.arg.template]
//@ expect: compile-fail
// Clang repeats the ambiguity and also diagnoses the recovered type.
//@ requires: clang>=22
//@ diag: 14:19 error "reference to 'V' is ambiguous"
//@ diag: 9:47 note "candidate found by name lookup is 'a::V'"
//@ diag: 10:47 note "candidate found by name lookup is 'b::V'"

namespace a { template<class T> constexpr int V = 1; }
namespace b { template<class T> constexpr int V = 2; }
using namespace a;
using namespace b;
template<template<class> auto X> struct Use { static constexpr auto v = X<int>; };
static_assert(Use<V>::v);
