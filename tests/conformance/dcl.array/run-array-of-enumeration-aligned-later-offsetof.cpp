// [support.types.layout]/1: `offsetof` into an array of an enumeration that is aligned
// after the array type was written is the distance in bytes between the object and the
// element, as emitted code addresses it: for an array at the start of the class and
// after a member, with the attribute on the definition (`A`, `C`) and on an opaque
// redeclaration (`B`). The constants were larger, 16 for `R<A>` and `m[1]` where the
// address is at 11 (WP-6345). Where the array starts differs from clang (WP-6641), so
// this test compares and prints no offset;
// dcl.array/run-array-of-enumeration-aligned-later-class-layout.cpp has the numbers.
//@ std: c++20
//@ expect: run
//@ stdout: A: first 1 1 1, after a member 1 1 1
//@ stdout: B: first 1 1 1, after a member 1 1 1
//@ stdout: C: first 1 1 1, after a member 1 1 1
extern "C" int printf(const char *, ...);
#define CLASSES(E) typedef E E##3[3]; struct M##E { E##3 m[4]; }; struct R##E { char c; E##3 m[4]; };
enum A : char; CLASSES(A) enum __attribute__((aligned(8))) A : char { a };
enum B : char; CLASSES(B) enum __attribute__((aligned(8))) B : char; enum B : char { b };
enum C : char; CLASSES(C) enum __attribute__((aligned(2))) C : char { c };

alignas(64) char buf[128];
template <int N> struct Constant { static constexpr int value = N; };
#define AGREE(T, m) (Constant<__builtin_offsetof(T, m)>::value == (char *)&((T *)buf)->m - buf)
#define SHOW(E) \
  printf(#E ": first %d %d %d, after a member %d %d %d\n", AGREE(M##E, m[1]), AGREE(M##E, m[2][1]), AGREE(M##E, m[3][2]), \
         AGREE(R##E, m[1]), AGREE(R##E, m[2][1]), AGREE(R##E, m[3][2]))
int main() {
  SHOW(A); SHOW(B); SHOW(C);
}
