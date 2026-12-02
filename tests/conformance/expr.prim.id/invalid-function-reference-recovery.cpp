// [expr.prim.id]: a name whose lookup finds only invalid functions (here
// "illegal storage class on function") is an erroneous expression without
// a diagnostic of its own, as clang's `CheckDeclInExpr`: a call of it in
// an operand, an initializer or a `return` reports nothing, nor does a
// qualified name or a name not called. clang's parser classifies an
// unqualified name that starts a statement, a condition or a
// parenthesized expression, or follows a comma operator (`ClassifyName`
// through `isCXXDeclarationSpecifier`), which forms the overload set
// without that check: the call is resolved against the invalid function
// and its errors are reported.
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 24:1 error "illegal storage class on function"
//@ diag: 25:15 error "illegal storage class on function"
//@ diag: 35:10 error "no matching function for call to 'q'"
//@ diag: 24:13 note "candidate function not viable: requires 1 argument, but 2 were provided"
//@ diag: 36:3 error "no matching function for call to 'q'"
//@ diag: 24:13 note "candidate function not viable: requires 1 argument, but 2 were provided"
//@ diag: 37:4 error "no matching function for call to 'q'"
//@ diag: 24:13 note "candidate function not viable: requires 1 argument, but 2 were provided"
//@ diag: 38:7 error "no matching function for call to 'q'"
//@ diag: 24:13 note "candidate function not viable: requires 1 argument, but 2 were provided"
mutable int q(int);
namespace N { mutable int nq(int); }
template <int> struct S {};
void g(int);
int v() {
  int y = 0;
  y = q(1, 2);
  y + q(1, 2);
  int x = q(1, 2) + q();
  (void)q(1, 2);
  g(q(1, 2));
  y = 1, q(1, 2);
  q(1, 2) + 1;
  (q(1, 2));
  if (q(1, 2)) {}
  ::q(1, 2);
  N::nq(1, 2);
  auto p = q;
  q;
  return q(1, 2) + x;
}
