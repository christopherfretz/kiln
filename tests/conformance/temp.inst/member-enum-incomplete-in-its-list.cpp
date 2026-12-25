// [dcl.enum]/6: an unscoped enumeration without a fixed underlying type is
// incomplete until its closing brace, also in an instantiation. Not strict:
// clang adds a note "definition of 'A<int>::M' is not complete until the
// closing '}'" that kiln does not give, in or outside a template. WP-5944.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 11:51 error "invalid application of 'sizeof' to an incomplete type 'M'"
//@ diag: 13:63 error "invalid application of 'sizeof' to an incomplete type 'M'"
//@ diag: 15:54 error "invalid application of 'sizeof' to an incomplete type 'M'"
//@ diag: 17:56 error "invalid application of 'sizeof' to an incomplete type 'D<int>::M'"
template <class T> struct A { enum M { X = 1, Y = sizeof(M) }; };
template struct A<int>;
template <class T> struct B { struct In { enum M { X = 1, Y = sizeof(M) }; }; };
template struct B<int>;
template <class T> int block() { enum M { X = 1, Y = sizeof(M) }; return 0; }
template int block<int>();
template <class E> struct S { static constexpr int v = sizeof(E); };
template <class T> struct D { enum M { X = 1, Y = S<M>::v }; };
template struct D<int>;
