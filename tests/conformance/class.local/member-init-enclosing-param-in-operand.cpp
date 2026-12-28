// [class.local]/1, [basic.def.odr]/10 (WP-6464): a default member initializer or default argument
// of a local class is a context of its own, potentially evaluated also when the class stands in a
// statement expression in an unevaluated operand. What it names of the enclosing function's
// variables is an odr-use there, as it is outside an operand.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ xfail(clang): clang 19 and 22 accept `j = p` in the operand and outside it
//@ skip(gcc): GCC 14 and 16 reject a class defined in `sizeof`
//@ diag: 14:55 error "reference to local variable 'p' declared in enclosing function 'init'"
//@ diag: 14:14 note "'p' declared here"
//@ diag: 16:51 error "reference to local variable 'p' declared in enclosing function 'outside'"
//@ diag: 16:17 note "'p' declared here"
int init(int p) { return sizeof(({ struct L { int j = p; }; 1; })); }
int constant() { const int c = 1; return sizeof(({ struct L { int j = c; }; 1; })); }
int outside(int p) { return ({ struct L { int j = p; }; 1; }); }
