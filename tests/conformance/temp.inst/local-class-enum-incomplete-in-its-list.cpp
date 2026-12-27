// [dcl.enum]/6: the member enumeration of a local class without a fixed
// underlying type is incomplete until its closing brace, also in an
// instantiation. Clang 22 and 19 name it differently in the note. WP-5944.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 7:65 error "invalid application of 'sizeof' to an incomplete type 'M'"
template <class T> int local() { struct L { enum M { X = 1, Y = sizeof(M) }; }; return 0; }
template int local<int>();
