// `__builtin_clear_padding` of a class with an array of an enumeration written
// before the definition that raises the alignment to 8: the elements of the array
// follow each other as emitted code counts them, and none is cleared.
//@ std: c++20
//@ skip(clang): has no __builtin_clear_padding
//@ skip(gcc): ignores the attribute of the definition
//@ expect: run
//@ stdout: elements 1 2 3 4 5 6
//@ stdout: elements 1 2 3 4 5 6
extern "C" int printf(const char *, ...);
enum E : char;
typedef E A[3];
typedef A Attributed[2] __attribute__((aligned(4)));
struct M { A m[2]; };
struct N { Attributed m; };
enum __attribute__((aligned(8))) E : char { X };
template <class T> void run() {
  T t{};
  for (int i = 0; i < 6; ++i) t.m[i / 3][i % 3] = (E)(i + 1);
  __builtin_clear_padding(&t);
  printf("elements");
  for (int i = 0; i < 6; ++i) printf(" %d", (int)t.m[i / 3][i % 3]);
  printf("\n");
}
int main() {
  run<M>();
  run<N>();
}
