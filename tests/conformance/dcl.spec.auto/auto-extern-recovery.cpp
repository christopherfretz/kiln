// [dcl.spec.auto], [dcl.stc]: recover auto and extern through initializer checking.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 12:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 13:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 13:19 error "declaration of variable 'b' with deduced type 'auto' requires an initializer"
//@ diag: 14:20 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 14:24 error "declaration of block scope identifier with linkage cannot have an initializer"
void f() {
  auto extern int a = 4;
  auto extern int b;
  for (auto extern int c = 5; false; ) {}
}
