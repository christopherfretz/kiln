// [temp.names] Recover the base and continue to the template argument.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=gnu++23
//@ diag: 21:12 error "reference to 'Box' is ambiguous"
//@ diag: 19:26 note "candidate found by name lookup is 'Box'"
//@ diag: 18:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 23:32 error "reference to 'Box' is ambiguous" dup(clang)
//@ diag: 19:26 note "candidate found by name lookup is 'Box'"
//@ diag: 18:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 25:19 error "reference to 'Box' is ambiguous"
//@ diag: 19:26 note "candidate found by name lookup is 'Box'"
//@ diag: 18:43 note "candidate found by name lookup is 'acme::Box'"
//@ diag: 26:26 error "reference to 'Box' is ambiguous"
//@ diag: 19:26 note "candidate found by name lookup is 'Box'"
//@ diag: 18:43 note "candidate found by name lookup is 'acme::Box'"

namespace acme { template<class T> struct Box { static constexpr int v = 9; }; }
template<class T> struct Box { static constexpr int v = 1; };
using namespace acme;
struct D : Box<int> {};
template<template<class> class C> struct Use { static constexpr int v = C<int>::v; };
int main() { return D::v + Use<Box>::v; }

template<> struct Box<bool> {};
template<class T> struct Box<T*> {};
