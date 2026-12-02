// [dcl.spec.auto], [dcl.stc]: recover auto and extern through initializer checking.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 10:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 10:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 11:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 11:19 error "declaration of variable 'b' with deduced type 'auto' requires an initializer"
void f() {
  auto extern int a = 4;
  auto extern int b;
}
