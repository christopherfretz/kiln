// [temp.friend]/8-9: a friend declaration that names a constructor template's
// specialization and has a trailing requires-clause and a default argument
// is reported for the requires-clause only (clang 19/22 give the same one
// error; GCC 13/14/16.1 reject it too). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 10:30 error "non-template friend declaration with a requires clause must be a definition"
struct B { template<class T> B(T); };
template<class T> struct A { friend B::B(T = 1) requires true; };
