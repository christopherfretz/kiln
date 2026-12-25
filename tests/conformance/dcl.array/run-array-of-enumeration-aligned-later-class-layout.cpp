// [class.mem.general]/23: a class with an array of an enumeration as a member,
// written while the enumeration was opaque and laid out after a definition that
// raises the alignment to 8. Known difference from clang and GCC (WP-6246),
// pinned as it is: the array takes a multiple of the alignment as a member, so
// `S` has 16 bytes, not 4, and `t` is at 8, not 3. Constants (the first two of
// a line where there are four) and emitted code agree. The classes have padding,
// so they have no unique object representations (WP-6345). `Templates`: the same in a
// template that names an array written before, or has a constant bound; with a
// dependent bound such a member is an error
// (array-of-enumeration-aligned-later-member-of-template-errors.cpp).
//@ std: c++20
//@ skip(clang): S 4 3 4 3: the array has the size it was written with
//@ skip(gcc): ignores the attribute of the definition
//@ expect: run
//@ stdout: S 16 8 16 8
//@ stdout: Rows 32 24 32 24
//@ stdout: Last 16 16 8
//@ stdout: Two 16 16 8
//@ stdout: Base 24 24 16
//@ stdout: Bits 16 16
//@ stdout: U 8 8
//@ stdout: Packed 9 9 8
//@ stdout: unique 0 0
//@ stdout: Templates 8 8 8 24 8
extern "C" int printf(const char *, ...);
enum E : char;
typedef E A[3];
struct S { E a[3]; char t; };
struct Rows { E a[3][2]; char t; };
struct Last { char c; E a[3]; };
struct Two { A a, b; };
struct Base : S { char u; };
struct Bits { E a[3]; unsigned char b : 3; };
union U { E a[3]; char c; };
struct __attribute__((packed)) Packed { E a[3]; char t; };
template <class T> struct Parameter { T a; };
struct Plain { typedef E type[3]; };
template <class T> struct Typename { typename T::type a; };
template <int N> struct Pairs { E a[N][2]; };
template <class T> int copied(T &a) { auto f = [a] { return a[0]; }; return sizeof(f); }
template <int N> struct Constant { E a[3]; };
A plain;
enum __attribute__((aligned(8))) E : char { X };
#define OFF(T, m) (int)((char *)&((T *)buf)->m - buf)
#define STEP(T) (int)((char *)((T *)buf + 1) - buf)
alignas(64) char buf[256];
constexpr int size = sizeof(S), offset = __builtin_offsetof(S, t);
int main() {
  printf("S %d %d %d %d\n", size, offset, STEP(S), OFF(S, t));
  printf("Rows %d %d %d %d\n", (int)sizeof(Rows), (int)__builtin_offsetof(Rows, t), STEP(Rows), OFF(Rows, t));
  printf("Last %d %d %d\n", (int)sizeof(Last), STEP(Last), OFF(Last, a));
  printf("Two %d %d %d\n", (int)sizeof(Two), STEP(Two), OFF(Two, b));
  printf("Base %d %d %d\n", (int)sizeof(Base), STEP(Base), OFF(Base, u));
  printf("Bits %d %d\n", (int)sizeof(Bits), STEP(Bits));
  printf("U %d %d\n", (int)sizeof(U), STEP(U));
  printf("Packed %d %d %d\n", (int)sizeof(Packed), STEP(Packed), OFF(Packed, t));
  printf("unique %d %d\n", __has_unique_object_representations(S), __has_unique_object_representations(Two));
  printf("Templates %d %d %d %d %d\n", (int)sizeof(Parameter<A>), (int)sizeof(Typename<Plain>), copied(plain), (int)sizeof(Pairs<3>),
         (int)sizeof(Constant<3>));
}
