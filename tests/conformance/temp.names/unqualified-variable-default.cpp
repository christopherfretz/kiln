// [temp.param]
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 13:35 error "reference to 'V' is ambiguous"
//@ diag: 9:47 note "candidate found by name lookup is 'a::V'"
//@ diag: 10:47 note "candidate found by name lookup is 'b::V'"

namespace a { template<class T> constexpr int V = 1; }
namespace b { template<class T> constexpr int V = 2; }
using namespace a;
using namespace b;
template<template<class> auto X = V> struct Use {};
