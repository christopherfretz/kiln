// C11 6.5.1.1p2: the C2y incomplete association extension still reaches
// the selection step when the diagnostic is promoted.
//@ expect: compile-fail
//@ std: c23
//@ requires: clang>=22
//@ args: -Werror=c2y-extensions
//@ skip(clang): Clang 22 suppresses the no-match diagnostic when the extension is promoted
//@ strict-diags
//@ diag: 13:21 error "incomplete type 'struct Incomplete' in a '_Generic' association is a C2y extension"
//@ diag: 13:18 error "controlling expression type 'int' not compatible with any generic association type"

struct Incomplete;
int a = _Generic(1, struct Incomplete: 1);
