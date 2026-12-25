// KNOWN DEVIATION (WP-6246), pinned as it is today: an array of an enumeration
// aligned later, with an alias template that ignores its argument as the element
// type, is an error as a member of an instantiated class or as a lambda's copy.
// clang and GCC accept it with the size of its elements, 3; a class layout would
// give 8 here (WP-6345). An array of a dependent type `T` is not concerned: it is
// checked in the instantiation, by clang too.
//@ std: c++20
//@ skip(clang): accepts S and copied; rejects only the last
//@ skip(gcc): accepts them
//@ expect: compile-fail
//@ diag: 16 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 17 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 18 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <class T> using X = E;
template <class T> struct S { X<T> a[3]; };
template <class T> int copied() { X<T> a[3] = {}; auto f = [a] { return a[0]; }; return sizeof(f); }
template <class T> int checked_later() { T a[3]; return sizeof(a); }
enum __attribute__((aligned(8))) E : char { Z };
int s = sizeof(S<int>), c = copied<int>(), t = checked_later<E>();
