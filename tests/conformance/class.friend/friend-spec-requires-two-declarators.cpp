// [temp.friend]/9: each declarator of a friend declaration with a trailing
// requires-clause is reported, all at the start of the declaration (clang
// 19/22 give the same two errors; GCC 13/14/16.1 reject both too). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ diag: 10:30 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 10:30 error "non-template friend declaration with a requires clause must be a definition"
struct B { template<class T> int m(T); };
template<class T> struct D { friend int B::m(int) requires true, B::m(char) requires true; };
