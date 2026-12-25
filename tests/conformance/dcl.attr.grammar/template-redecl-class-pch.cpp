// [dcl.attr.grammar], GNU `packed` / `aligned`, [dcl.align]/6: the layout
// attributes of an earlier declaration of a class template, member class or
// friend class template hold for its specializations; a partial or explicit
// specialization has only its definition's. As clang (g++ agrees on the
// class templates). spec/sema-templates.md "Attributes of a specialization"
// (WP-5800).
// The same from a precompiled header.
//@ expect: run
//@ std: c++20
//@ pch: Inputs/template-redecl-classes.h
//@ stdout: 5
#include "Inputs/template-redecl-classes-check.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d\n", local_class<int>()); }
