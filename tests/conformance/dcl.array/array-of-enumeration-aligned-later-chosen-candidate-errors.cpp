// KNOWN DEVIATION (WP-6246), pinned as it is today: overload resolution chooses the first
// `pick`, as clang does ([temp.deduct.general]/8: its array is valid, checked where it is
// written, before a definition raised the alignment of the enumeration). kiln dropped that
// candidate before WP-6345 and called the second one. The array makes a class member of an
// array of the enumeration an error, here of one with a constant bound that was accepted
// with the wrong overload.
//@ std: c++20
//@ skip(clang): accepts it, sizeof(pick<3>(0)) is 1
//@ skip(gcc): accepts it, sizeof(pick<3>(0)) is 1
//@ expect: compile-fail
//@ diag: 19 error "size of array element of type 'E' (1 bytes) isn't a multiple of its alignment (8 bytes)"
enum E : char;
typedef E Three[3];
template <class T> struct Parameter { T a; };
template <int N> char (&pick(int, decltype(sizeof(E[N])) = 0))[1];
template <int N> char (&pick(long))[2];
enum __attribute__((aligned(8))) E : char { X };
static_assert(sizeof(pick<3>(0)) == 1);
int size = sizeof(Parameter<Three>);
