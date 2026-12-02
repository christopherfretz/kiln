// C23 [6.7.1], [6.7.9]: recover C23 auto and extern through initializer checking.
//@ std: c23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 13:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 14:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 14:19 error "declaration of variable 'b' with deduced type 'auto' requires an initializer"
//@ diag: 15:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 15:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 16:10 error "cannot combine with previous 'extern' declaration specifier"
void f(void) {
  auto extern int a = 4;
  auto extern int b;
  extern auto int c = 4;
  extern auto int d;
}
