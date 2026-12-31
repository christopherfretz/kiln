// [temp.arg.template]
//@ expect: compile-fail
// Clang repeats the ambiguity and also diagnoses the recovered type.
//@ requires: clang>=22
//@ diag: 14:19 error "reference to 'K' is ambiguous"
//@ diag: 9:41 note "candidate found by name lookup is 'a::K'"
//@ diag: 10:41 note "candidate found by name lookup is 'b::K'"

namespace a { template<class T> concept K = true; }
namespace b { template<class T> concept K = false; }
using namespace a;
using namespace b;
template<template<class> concept X> struct Use { static constexpr auto v = X<int>; };
static_assert(Use<K>::v);
