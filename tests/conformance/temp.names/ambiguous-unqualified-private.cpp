// [class.member.lookup], [class.access] No access check on the recovery choice.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:23 error "member 'V' found in multiple base classes of different types" dup(clang)
//@ diag: 8:34 note "member found by ambiguous name lookup"
//@ diag: 9:35 note "member found by ambiguous name lookup"

class L { template<class> struct V {}; };
struct R { template<class> struct V {}; };
template<template<class> class C> struct Use {};
struct D : L, R { Use<V> u; };
