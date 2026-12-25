// [EXT] KNOWN DEVIATION (WP-6641), pinned as it is today: `alignof` of an element whose
// array was declared before the enumeration got its `aligned` attribute. clang keeps the
// alignment it computed for the array, 1; kiln has one alignment for the enumeration
// after its definition, with the attribute on the definition (`F`) or on an opaque
// redeclaration before it (`E`; 1 before WP-6345).
//@ std: c++20
//@ skip(clang): prints 1 1 8 3 on both lines, clang 19 prints 1 1 1 3
//@ skip(gcc): ignores an attribute after the first declaration
//@ expect: run
//@ stdout: E 8 8 8 3
//@ stdout: F 8 8 8 3
extern "C" int printf(const char *, ...);
enum E : char;
E e[3];
enum __attribute__((aligned(8))) E : char;
enum E : char { X };
enum F : char;
F f[3];
enum __attribute__((aligned(8))) F : char { Y };
int main() {
  printf("E %d %d %d %d\n", (int)alignof(e[0]), (int)__alignof__(e[1]), (int)alignof(E), (int)sizeof(e));
  printf("F %d %d %d %d\n", (int)alignof(f[0]), (int)__alignof__(f[1]), (int)alignof(F), (int)sizeof(f));
}
