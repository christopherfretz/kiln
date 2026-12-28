// [dcl.fct.default]/4: as pch-friend-default-arg.cpp, for a friend
// function.
//@ expect: compile-ok
//@ pch: Inputs/friend_default_arg_function.h
//@ verify
//@ skip(clang): accepts a friend function that redeclares once instantiated

// expected-error@Inputs/friend_default_arg_function.h:2 {{friend declaration specifying a default argument must be the only declaration}}
// expected-note@Inputs/friend_default_arg_function.h:1 {{previous declaration is here}}
A<int> a; // expected-note {{in instantiation of template class 'A<int>' requested here}}

// expected-error@Inputs/friend_default_arg_function.h:3 {{friend declaration specifying a default argument must be the only declaration}}
int late(int, int); // expected-note {{previous declaration is here}}
B<int> b; // expected-note {{in instantiation of template class 'B<int>' requested here}}

// expected-error@+2 {{friend declaration specifying a default argument must be the only declaration}}
// expected-note@Inputs/friend_default_arg_function.h:4 {{previous declaration is here}}
template <class T> struct C { friend int early(T, int = 1) { return 1; } };
C<int> c; // expected-note {{in instantiation of template class 'C<int>' requested here}}
