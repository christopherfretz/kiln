// [temp.param]
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 13:38 error "reference to 'K' is ambiguous"
//@ diag: 9:41 note "candidate found by name lookup is 'a::K'"
//@ diag: 10:41 note "candidate found by name lookup is 'b::K'"

namespace a { template<class T> concept K = true; }
namespace b { template<class T> concept K = false; }
using namespace a;
using namespace b;
template<template<class> concept X = K> struct Use {};
