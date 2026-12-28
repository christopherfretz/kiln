// [class.mem.general]/23: a class with an array of an enumeration as a member,
// written while the enumeration was opaque and laid out after a definition that
// raises the alignment to 8. Known difference from clang and GCC (WP-6641),
// pinned as it is: the array takes a multiple of the alignment as a member, so
// `S` has 16 bytes, not 4, and `t` is at 8, not 3. Constants (the first two of
// a line where there are four) and emitted code agree. The trait is 1, as in clang,
// for a class of such arrays only; for `S` it is 0, clang 1 (WP-6641).
// `offsetof` into the array and the address agree, for the first member (`M`; 8 and 9
// before WP-6345) and for a later one (`R`; 16 and 25; clang and GCC: 4 and 8).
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
//@ stdout: unique 0 1 1 0
//@ stdout: into M 3 3, 4 4
//@ stdout: into R 11 11, 15 15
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
union V { E a[3]; };
struct M { A m[4]; };
struct R { char c; A m[4]; };
struct __attribute__((packed)) Packed { E a[3]; char t; };
enum __attribute__((aligned(8))) E : char { X };
#define OFF(T, m) (int)((char *)&((T *)buf)->m - buf)
#define STEP(T) (int)((char *)((T *)buf + 1) - buf)
alignas(64) char buf[256];
constexpr int size = sizeof(S), offset = __builtin_offsetof(S, t);
constexpr int intoM[] = {__builtin_offsetof(M, m[1]), __builtin_offsetof(M, m[1][1])};
constexpr int intoR[] = {__builtin_offsetof(R, m[1]), __builtin_offsetof(R, m[2][1])};
int main() {
  printf("S %d %d %d %d\n", size, offset, STEP(S), OFF(S, t));
  printf("Rows %d %d %d %d\n", (int)sizeof(Rows), (int)__builtin_offsetof(Rows, t), STEP(Rows), OFF(Rows, t));
  printf("Last %d %d %d\n", (int)sizeof(Last), STEP(Last), OFF(Last, a));
  printf("Two %d %d %d\n", (int)sizeof(Two), STEP(Two), OFF(Two, b));
  printf("Base %d %d %d\n", (int)sizeof(Base), STEP(Base), OFF(Base, u));
  printf("Bits %d %d\n", (int)sizeof(Bits), STEP(Bits));
  printf("U %d %d\n", (int)sizeof(U), STEP(U));
  printf("Packed %d %d %d\n", (int)sizeof(Packed), STEP(Packed), OFF(Packed, t));
  printf("unique %d %d %d %d\n", __has_unique_object_representations(S), __has_unique_object_representations(Two),
         __has_unique_object_representations(V), __has_unique_object_representations(U));
  printf("into M %d %d, %d %d\n", intoM[0], OFF(M, m[1]), intoM[1], OFF(M, m[1][1]));
  printf("into R %d %d, %d %d\n", intoR[0], OFF(R, m[1]), intoR[1], OFF(R, m[2][1]));
}
