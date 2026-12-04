// [dcl.link], [basic.link]: redeclarations across C++ linkage blocks and namespace openings.
//@ std: c++20
//@ strict-diags
//@ args: -fkiln-written-refs
//@ written-refs: spec-redecl-transparent-linkage.refs
#include "Inputs/spec-redecl-transparent-linkage.h"
static_assert(n::linked(Arg{}) == 7 && n::ordinary(Arg{}) == 7);
int read() { return n::variable<Arg>; }
