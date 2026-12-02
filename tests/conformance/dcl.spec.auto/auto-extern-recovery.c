// C23 [6.7.1], [6.7.9]: recover C23 auto and extern through initializer checking.
//@ std: c23
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 15:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 16:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 16:19 error "declaration of variable 'b' with deduced type 'auto' requires an initializer"
//@ diag: 17:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 17:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 18:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 19:20 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 19:24 error "declaration of block scope identifier with linkage cannot have an initializer"
void f(void) {
  auto extern int a = 4;
  auto extern int b;
  extern auto int c = 4;
  extern auto int d;
  for (auto extern int e = 5; 0; ) {}
}
