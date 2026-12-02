// A rejected block-scope extern initializer leaves an invalid variable.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 11:15 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 11:19 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 15:20 error "cannot combine with previous 'auto' declaration specifier"
//@ diag: 15:24 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 19:14 error "declaration of block scope identifier with linkage cannot have an initializer"
void f() {
  auto extern int c = 5;
  c = 3;
}
int h() {
  for (auto extern int i = 5; i < 2; ++i) {}
  return 0;
}
void typed() {
  extern int j = 5;
  j = 3;
}
