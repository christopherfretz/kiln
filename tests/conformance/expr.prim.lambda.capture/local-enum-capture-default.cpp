// WP-4405, [expr.prim.lambda.capture]/3: Clang 22 diagnoses the reference
// across the enumeration at the use of the local, even when the enum's
// lambda uses the same numbering stream as the enclosing function.
//@ expect: compile-fail
//@ requires: clang>=22
//@ std: c++20
//@ strict-diags
//@ diag: 12:22 error "non-local lambda expression cannot have a capture-default"
//@ diag: 12:34 error "reference to local variable 'n' declared in enclosing function 'f'"
//@ diag: 11:12 note "'n' declared here"
void f(int n) {
  enum { k = sizeof([=] { return n; }) };
}
