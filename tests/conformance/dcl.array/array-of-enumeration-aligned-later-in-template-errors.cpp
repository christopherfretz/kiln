// KNOWN DEVIATION (WP-6641), pinned as it is today: an array of an opaque enumeration
// in a template is checked again when the template is instantiated. If the definition
// has raised the enumeration's alignment above its size by then, the array is an
// error, although it was valid where it is written; clang and GCC accept all of these.
// In classes: dcl.array/array-of-enumeration-aligned-later-in-template-class-errors.cpp.
//@ std: c++20
//@ skip(clang): accepts them, sizeof(E[N]) is N
//@ skip(gcc): accepts them, sizeof(E[N]) is N
//@ expect: compile-fail
//@ diag: 19 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 20 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 21 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 22 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 23 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 24 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 25 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 26 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <class T> int variable(int n) { return alignof(E[n]); }
template <int N> int dependent() { return sizeof(E[N]); }
template <class T> using Alias = E[sizeof(T)];
template <int N> int local() { E a[N]; return sizeof(a); }
template <int N> void allocate() { delete[] new E[N]; }
template <int N> struct Unused { typedef E A[N]; };
template <int N> struct Static { static E a[N]; };
template <int N> int align_of_element() { E a[N]; return alignof(a[0]); }
enum __attribute__((aligned(8))) E : char { X };
int v0 = variable<int>(3);
int v1 = dependent<3>();
int v2 = sizeof(Alias<int>);
int v3 = local<3>();
int v4 = (allocate<3>(), 0);
int v5 = sizeof(Unused<3>);
int v6 = sizeof(Static<3>::a);
int v7 = align_of_element<3>();
