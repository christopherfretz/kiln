// [dcl.array]/1, [EXT]: an array of `AS[2]`, 8 bytes aligned to 16, is accepted if
// the inner array was written before the class was complete, or in a class template.
// kiln's answer, as before WP-6345; clang rejects the arrays, and GCC those in a
// template. The outer array takes a multiple of the alignment for each inner one
// in emitted code and in a class, and the sum of the sizes in `sizeof`.
//@ std: c++20
//@ skip(clang): rejects the arrays
//@ skip(gcc): rejects the arrays in a template
//@ expect: run
//@ stdout: 24 48 24, unique 1, member 32 16
extern "C" int printf(const char *, ...);
struct S;
typedef S AS __attribute__((aligned(16)));
typedef AS A2[2];
template <int N> struct Q { AS a[N][2]; };
struct S { int x; };
A2 a[3];
template <class T> struct W {
  typedef T V __attribute__((aligned(16)));
  typedef V VV[2];
};
int variable(int n) { return sizeof(W<int>::VV[n]); }
struct D { A2 a; A2 b; };
struct M { A2 a; char c; };
int main() {
  printf("%d %d %d, unique %d, member %d %d\n", (int)sizeof(a), (int)sizeof(Q<3>), variable(3),
         __has_unique_object_representations(D), (int)sizeof(M), (int)__builtin_offsetof(M, c));
}
