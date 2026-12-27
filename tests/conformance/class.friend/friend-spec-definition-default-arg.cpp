// [class.friend]/6: a friend definition that names a constructor template's
// specialization is reported for its qualified name only, not for its default
// argument as well, in an ordinary class and in a class template (clang 19/22
// and GCC 13/14/16.1 reject both). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang reports the default argument of E's friend too, twice
//@ diag: 12:19 error "friend function definition cannot be qualified with 'B"
//@ diag: 13:37 error "friend function definition cannot be qualified with 'B"
struct B { template<class T> B(T); };
struct E { friend B::B(int = 1) {} };
template<class T> struct D { friend B::B(T = 1) {} };
