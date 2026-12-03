// An enabled extension is still an error with -pedantic-errors.
// The default-off zero-length array diagnostic stays silenced.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ args: -pedantic-errors -Werror=zero-length-array
//@ diag: 11:50 error "ISO C++ requires field designators to be specified in declaration order; field 'b' will be initialized after field 'a'"
//@ diag: 11:42 note "previous initialization for field 'b' is here"
struct Pair { int a, b; };
__extension__ template<class T>
Pair from_template(T) { return Pair{.b = 1, .a = 2}; }
__extension__ int z[0];
