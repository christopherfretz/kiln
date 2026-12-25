// [dcl.fct.default]/4: a default argument belongs to the declarations of its
// block. The parameter of `pick` in another block has none, and the call there
// has no CXXDefaultArgExpr; a later declaration in the same block inherits it.
//@ expect: ast
int pick(int, int);
int pick(long);
int siblings() {
  { int pick(int, int = 12); int pick(int, int); pick(0); }
  { int pick(int, int); int pick(long); pick(0); }
  return 0;
}
int nested() {
  int pick(int, int = 13);
  { int pick(int, int); int pick(long); pick(0); }
  return pick(0);
}
