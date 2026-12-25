// [dcl.array]/1, known deviation (WP-6641): an array of an opaque enumeration in a
// template is rejected when it is instantiated after a definition with `aligned`,
// clang and GCC accept it. No such program compiles with a wrong size: a lambda that
// captures an element or the array, a class with the array in an anonymous union, a
// template argument, an element named through an alias template.
//@ std: c++20
//@ skip(clang): accepts the arrays
//@ skip(gcc): accepts the arrays
//@ expect: compile-fail
//@ diag: 17 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 18 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 19 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 21 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 23 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
template <class T, class...> using First = T;
template <int N> int element() { E a[N] = {}; auto x = a[0]; auto l = [x] { return x; }; return sizeof(l); }
template <int N> int array() { E a[N] = {}; auto l = [a] { return a[0]; }; return sizeof(l); }
template <int N> struct Anonymous { union { E a[N]; }; char c; };
template <class T> struct W { T t; char c; };
template <int N> int argument() { return sizeof(W<E[N]>); }
template <class T>
int alias() { return sizeof(First<E, T>[2]); }
enum __attribute__((aligned(8))) E : char { e };
int a = element<3>() + array<3>() + sizeof(Anonymous<3>) + argument<3>() + alias<int>();
