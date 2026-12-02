// [dcl.fct.default]/4: a redeclaration of a friend that specifies a
// default argument is "friend declaration specifying a default argument
// must be the only declaration"; as clang (`MergeCXXFunctionDecl`), the
// redeclaration is invalid and redeclares nothing. Lookup that finds only
// it makes a reference an undiagnosed error (clang's `CheckDeclInExpr`):
// a call of it in an expression reports nothing more, also in another
// namespace (an extern "C" friend redeclared in `b`). A callee that
// starts a statement is classified as an overload set first (clang's
// `ClassifyName`), so the call is resolved against the invalid
// redeclaration, which inherited the friend's default argument only in
// the friend's own scope.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 27:16 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 25:50 note "previous declaration is here"
//@ diag: 31:3 error "no matching function for call to 'cf'"
//@ diag: 27:16 note "candidate function not viable: requires 1 argument, but 0 were provided"
//@ diag: 32:3 error "no matching function for call to 'cf'"
//@ diag: 27:16 note "candidate function not viable: requires 1 argument, but 2 were provided"
//@ diag: 37:5 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 36:23 note "previous declaration is here"
//@ diag: 41:3 error "no matching function for call to 'tf'"
//@ diag: 37:5 note "candidate function not viable: requires at most 1 argument, but 2 were provided"
namespace a { extern "C" { struct S { friend int cf(int = 4) { return 1; } }; } }
namespace b {
extern "C" int cf(int);
int u() { return cf(); }
int v() { return cf(1, 2) + cf("x"); }
void w() {
  cf();
  cf(1, 2);
}
}
int x() { return b::cf(); }
struct T { friend int tf(int = 4) { return 1; } };
int tf(int);
int y() { return tf() + tf(1, 2); }
void z() {
  tf();
  tf(1, 2);
}
