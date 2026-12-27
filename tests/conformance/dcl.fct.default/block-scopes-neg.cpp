// [dcl.fct.default]/4: a default argument of another block does not serve a
// call, nor the parameters after it; within one block it is not redefined.
// The accepted side: block-scopes-{overload,redefinition}-run.cpp.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:26 error "too few arguments to function call, expected 1, have 0"
//@ diag: 17:9 note "'g' declared here"
//@ diag: 21:26 error "too few arguments to function call, expected 1, have 0"
//@ diag: 21:9 note "'g' declared here"
//@ diag: 25:38 error "too few arguments to function call, expected 1, have 0"
//@ diag: 25:21 note "'g' declared here"
//@ diag: 30:23 error "missing default argument on parameter"
//@ diag: 34:13 error "redefinition of default argument"
//@ diag: 33:13 note "previous definition is here"
int sibling() {
  { int g(int = 1); }
  { int g(int); return g(); }
}
template <class T> int in_template() {
  { int g(int = 1); }
  { int g(int); return g(); }
}
int in_lambda() {
  int g(int = 1);
  auto l = [] { int g(int); return g(); };
  return l();
}
int missing() {
  int h(int, int = 1);
  { int h(int = 2, int); return 0; }
}
int one_block() {
  int k(int = 1);
  int k(int = 1);
  return k();
}
