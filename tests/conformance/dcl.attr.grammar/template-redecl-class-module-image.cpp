// [dcl.attr.grammar], GNU `packed` / `aligned`, [dcl.align]/6: the layout
// attributes of an earlier declaration of a class template, member class or
// friend class template hold for its specializations; a partial or explicit
// specialization has only its definition's. As clang (g++ agrees on the
// class templates). spec/sema-templates.md "Attributes of a specialization"
// (WP-5800).
// The same from the module's declaration image: the module unit completed
// some of the specializations, whose dependent and other alignment operands
// come in after their records.
//@ expect: run
//@ std: c++20
//@ args: -fkiln-bmi-image
//@ skip(clang): kiln-only flags
//@ module: template_redecl_classes=Inputs/template-redecl-classes.cppm
//@ stdout: 5 245
import template_redecl_classes;
#include "Inputs/template-redecl-classes-check.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d %d\n", local_class<int>(), completed); }
