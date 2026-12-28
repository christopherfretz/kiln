// [dcl.attr.grammar], GNU `packed` / `aligned`, [dcl.align]/6: the layout
// attributes of an earlier declaration of a class template, member class or
// friend class template hold for its specializations; a partial or explicit
// specialization has only its definition's. As clang (g++ agrees on the
// class templates). spec/sema-templates.md "Attributes of a specialization"
// (WP-5800).
// The layouts at run time, and by-value members and arrays of them.
//@ expect: run
//@ std: c++20
//@ stdout: 5 5 15 7
#include "Inputs/template-redecl-classes.h"
#include "Inputs/template-redecl-classes-check.h"
extern "C" int printf(const char *, ...);
struct Holds { char c; First<int> f; Outer<int>::M m; char d; };
First<int> a[3];
int main() {
  a[2].i = 7;
  int i;
  __builtin_memcpy(&i, reinterpret_cast<char *>(a) + 11, sizeof i);
  printf("%d %d %d %d\n", local_class<int>(), (int)__builtin_offsetof(Holds, m) - 1,
         (int)sizeof a, i);
}
