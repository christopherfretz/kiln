// [dcl.array]/1: an array of an enumeration whose alignment an opaque
// redeclaration raised above its size is rejected as one whose definition did
// (dcl.array/over-aligned-enum-element-errors.cpp); it was accepted, with
// elements off their alignment (WP-6345).
//@ std: c++20
//@ skip(gcc): ignores an attribute after the first declaration
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:4 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (4 bytes)"
//@ diag: 15:36 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (4 bytes)"
//@ diag: 16:8 note "in instantiation of template class 'Arr<E>' requested here"
enum E : char; enum __attribute__((aligned(4))) E : char;
enum E : char { X };
E a[2];
template <class T> struct Arr { T t[2]; };
Arr<E> x;
