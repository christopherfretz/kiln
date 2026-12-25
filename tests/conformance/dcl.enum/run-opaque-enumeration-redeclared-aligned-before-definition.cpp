// KNOWN DEVIATION (WP-6404), pinned as it is today, not as it should be: an
// `aligned` attribute on an opaque redeclaration counts only from the
// definition of the enumeration on. Before it, and without one, kiln uses the
// first declaration's alignment (1), as clang 19 and GCC do; clang 22 uses that
// of the declaration a name refers to (4), and 4 is the target. In a template
// clang 22 has 1 too.
//@ std: c++20
//@ skip(clang): clang 22 prints 4 4, 4, 8 and 4, and rejects the array
//@ expect: run
//@ stdout: alignof 1 1
//@ stdout: variable 1
//@ stdout: class 2
//@ stdout: alignas 1
//@ stdout: array 3
//@ stdout: template 1
extern "C" int printf(const char *, ...);
enum A : char; enum __attribute__((aligned(4))) A : char;
enum B : char; enum __attribute__((aligned(4))) B : char;
enum C : char; enum __attribute__((aligned(4))) C : char;
enum D : char; enum __attribute__((aligned(4))) D : char;
enum F : char; enum __attribute__((aligned(4))) F : char;
enum G : char; enum __attribute__((aligned(4))) G : char;

constexpr int constant = alignof(A);
int emitted() { return alignof(A); }
B variable;
struct Holder { char c; C e; };
struct Aligned { alignas(D) char c; };
template <class T> struct Template { static constexpr int value = alignof(T); };

int main() {
  printf("alignof %d %d\n", constant, emitted());
  printf("variable %d\n", (int)__alignof__(variable));
  printf("class %d\n", (int)sizeof(Holder));
  printf("alignas %d\n", (int)alignof(Aligned));
  printf("array %d\n", (int)sizeof(F[3]));
  printf("template %d\n", Template<G>::value);
}
