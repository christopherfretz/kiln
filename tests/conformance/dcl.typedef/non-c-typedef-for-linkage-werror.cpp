// [dcl.typedef]/9 (WP-4096): -Werror=non-c-typedef-for-linkage promotes
// the warning to an error for both typedef and alias declarations.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Werror=non-c-typedef-for-linkage
//@ diag: 13:15 error "anonymous non-C-compatible type given name for linkage purposes by typedef declaration; add a tag name here"
//@ diag: 13:18 note "type is not C-compatible due to this member declaration"
//@ diag: 13:42 note "type is given name 'T1' for linkage purposes by this typedef declaration"
//@ diag: 14:18 error "anonymous non-C-compatible type given name for linkage purposes by alias declaration; add a tag name here"
//@ diag: 14:21 note "type is not C-compatible due to this member declaration"
//@ diag: 14:7 note "type is given name 'U1' for linkage purposes by this alias declaration"
typedef struct { int f() { return 1; } } T1;
using U1 = struct { int f() { return 1; } };
