// [namespace.udecl]/1, [dcl.type.elab]/2: a using-declaration of a header
// unit that names a typedef-name for a class
// (tag-beside-type-name-using.cpp) still names it for the importer, in a
// block and in a friend declaration.
//@ std: c++20
//@ args: -Wno-experimental-header-units
//@ header-unit: "Inputs/tag-using.h"
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:31 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 15:31 error "typedef 'S' cannot be referenced with the 'struct' specifier"
//@ diag: 16:39 error "typedef 'S' cannot be referenced with the 'struct' specifier"
import "Inputs/tag-using.h";
int f1() { using a::S; struct S *p = 0; return !p; }
int f2() { using d::S; struct S *p = 0; return !p; }
namespace d { class K { friend struct S; int k; }; }
int g1() { using N::S; using M::S; struct S *p = 0; return !p; }
namespace dk { class K { friend struct S; int k; }; }
