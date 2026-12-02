// Clang 19 additionally diagnoses the extern variable's scope.
//@ std: c23
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 9:20 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 9:24 error "declaration of block scope identifier with linkage cannot have an initializer"
void f(void) {
  for (auto extern int i = 5; 0; ) {}
}
