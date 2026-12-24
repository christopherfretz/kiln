// [dcl.fct.default]/4: a default argument that the friend of a class
// template adds to an earlier function template, with the class, the
// earlier declaration or both in a precompiled header.
//@ expect: compile-ok
//@ pch: Inputs/friend_default_arg.h
//@ verify

// expected-error@Inputs/friend_default_arg.h:2 {{default arguments cannot be added to a function template that has already been declared}}
// expected-note@Inputs/friend_default_arg.h:1 {{previous template declaration is here}}
A<int> a; // expected-note {{in instantiation of template class 'A<int>' requested here}}

// expected-error@Inputs/friend_default_arg.h:3 {{default arguments cannot be added to a function template that has already been declared}}
template <class U> int late(U, int); // expected-note {{previous template declaration is here}}
B<int> b; // expected-note {{in instantiation of template class 'B<int>' requested here}}

// expected-error@+2 {{default arguments cannot be added to a function template that has already been declared}}
// expected-note@Inputs/friend_default_arg.h:4 {{previous template declaration is here}}
template <class T> struct C { template <class U> friend int early(U, int = 1) { return 1; } };
C<int> c; // expected-note {{in instantiation of template class 'C<int>' requested here}}
