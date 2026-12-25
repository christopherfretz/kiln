// [class.mem.general]/23: a class member whose type is an opaque enumeration, or an
// array of it, takes the alignment of a later definition. Known difference from clang
// and GCC (WP-6246), pinned as it is, in a program where an array is accepted only
// because it was checked where it is written (`Cured`, WP-6345), and alike in one
// without it:
// - `Before`: a class with such an array, declared before the first array of that kind
//   is instantiated, has 8 bytes, not 3; after it, the member is an error
//   (array-of-enumeration-aligned-later-member-of-template-errors.cpp).
// - `Element`: a lambda's copy of one element has 8 bytes, not 1, for a dependent bound
//   and for a constant one.
// - `Discarded`: an array that only a discarded overload candidate forms changes
//   nothing: the class of the array has 8 bytes (clang 22 too), and is no error.
//@ std: c++20
//@ skip(clang): Before 3, Element 1 1, Discarded 1 8 (clang 22) or 1 3
//@ skip(gcc): ignores the attribute of the definition
//@ expect: run
//@ stdout: Discarded 1 8
//@ stdout: Before 8
//@ stdout: Cured 3
//@ stdout: Element 8 8
extern "C" int printf(const char *, ...);
enum E : char;
typedef E Three[3];
struct Before { E a[3]; };
template <class T> struct Parameter { T a; };
template <class T> auto probe(int) -> decltype(sizeof(E[sizeof(T)]) + typename T::none());
template <class T> char probe(...);
template <int N> int array() { E a[N]; return sizeof(a); }
template <int N> int element() { E a[N] = {}; auto x = a[0]; auto f = [x] { return x; }; return sizeof(f); }
template <int N> int constant() { E a[3] = {}; auto x = a[N]; auto f = [x] { return x; }; return sizeof(f); }
enum __attribute__((aligned(8))) E : char { X };
int main() {
  int candidate = sizeof(probe<int>(0));
  printf("Discarded %d %d\n", candidate, (int)sizeof(Parameter<Three>));
  printf("Before %d\n", (int)sizeof(Before));
  printf("Cured %d\n", array<3>());
  printf("Element %d %d\n", element<3>(), constant<0>());
}
