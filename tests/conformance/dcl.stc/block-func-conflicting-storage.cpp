// [dcl.stc]/1 (WP-3958): a conflicting second storage-class specifier on a
// declaration is diagnosed and dropped without invalidating the preceding
// valid specifier or the declaration itself, so subsequent calls or uses
// are still checked (matching clang).
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 27:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 28:9 error "too many arguments to function call, expected 1, have 2"
//@ diag: 27:22 note "'bl' declared here"
//@ diag: 30:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 31:10 error "too many arguments to function call, expected 1, have 2"
//@ diag: 30:21 note "'bl2' declared here"
//@ diag: 33:10 error "cannot combine with previous 'static' declaration specifier"
//@ diag: 33:3 error "function declared in block scope cannot have 'static' storage class"
//@ diag: 34:10 error "too many arguments to function call, expected 1, have 2"
//@ diag: 33:21 note "'bl3' declared here"
//@ diag: 36:11 error "cannot combine with previous 'mutable' declaration specifier"
//@ diag: 36:3 error "illegal storage class on function"
//@ diag: 39:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 40:10 error "too many arguments to function call, expected 1, have 2"
//@ diag: 39:23 note "'bl5' declared here"
//@ diag: 42:10 error "cannot combine with previous 'extern' declaration specifier"
//@ diag: 44:7 error "assigning to 'int' from incompatible type 'Tag'"

void lf() {
  extern mutable int bl(int);
  bl(1, 2);

  extern static int bl2(int);
  bl2(1, 2);

  static extern int bl3(int);
  bl3(1, 2);

  mutable extern int bl4(int);
  bl4(1, 2);

  extern register int bl5(int);
  bl5(1, 2);

  extern mutable int x;
  struct Tag {};
  x = Tag{};
}
