// nothrow-trait-definition-put-back-run.cpp for a class like those of
// libraries: a policy whose default member initializer asks a trait, read
// through a temporary by the initializer of another class (WP-5832).
//@ std: c++14
//@ expect: compile-ok
//@ skip(clang): clang diagnoses the error at the template's definition
template <class U> struct Policy { bool fast = __is_nothrow_constructible(U); };
template <class U> struct Box { U *p = nullptr; bool fast = Policy<U>().fast; };

struct Later;
struct Z { Box<Later> b; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };

Policy<Later> policy;
Box<Later> box;
Z z;
static_assert(__is_nothrow_constructible(Policy<Later>), "");
static_assert(__is_nothrow_constructible(Z), "");
