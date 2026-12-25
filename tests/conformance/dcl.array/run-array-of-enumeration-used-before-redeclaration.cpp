// [dcl.array]/1: an enumeration is used, by `alignof(E)` and in the array type
// `A`, before an opaque redeclaration raises its alignment. After the definition
// it has that alignment, 4, at each level, so `E[3]` can no longer be formed:
// the partial specialization and the array parameter do not match, and the
// requirement is false. clang 19 keeps the alignment it was asked for first and
// prints 1 1, 3, 1, 1; kiln has clang 22's answers at level 19 too, a known
// deviation (docs/status/deviations.md, WP-6345).
//@ std: c++20
//@ skip(clang): clang 19 prints 1 1, 3, 1, 1; clang 22 agrees
//@ skip(gcc): ignores the attribute of a redeclaration
//@ expect: run
//@ stdout: alignof 1 4
//@ stdout: partial specialization 0
//@ stdout: deduced 2
//@ stdout: concept 0
extern "C" int printf(const char *, ...);
enum E : char;
typedef E A[3];
A array;
constexpr int asked = alignof(E);
template <class T> struct Extent { static constexpr int value = 0; };
template <class T, int N> struct Extent<T[N]> { static constexpr int value = N; };
template <class T, int N> int g(T (&)[N]) { return 1; }
template <class T> int g(T &) { return 2; }
template <class T> concept Array = requires { sizeof(T[3]); };
enum __attribute__((aligned(4))) E : char;
enum E : char { X };
int main() {
  printf("alignof %d %d\n", asked, (int)alignof(E));
  printf("partial specialization %d\n", Extent<A>::value);
  printf("deduced %d\n", g(array));
  printf("concept %d\n", Array<E>);
}
