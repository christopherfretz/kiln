// [basic.lookup.elab]
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang stops at the data member

template<class T> struct B {};
struct E { int B; struct B<int> x; };
