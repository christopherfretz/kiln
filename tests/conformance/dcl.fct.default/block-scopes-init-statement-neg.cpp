// [dcl.fct.default]/4: in one scope every parameter after one with a default
// argument has one too. The declaration in the block under an init-statement
// does not take the default of the init-statement's, so its second parameter
// has none. clang takes the two scopes as one and accepts it, GCC rejects it.
// See docs/status/deviations.md.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19 and 22 merge the default arguments of the two scopes
//@ diag: 14:73 error "missing default argument on parameter"
//@ diag: 15:76 error "missing default argument on parameter"
//@ diag: 18:23 error "missing default argument on parameter"
//@ diag: 19:14 error "too few arguments to function call, expected 2, have 0"
//@ diag: 18:9 note "'h' declared here"
void condition(int n) { if (int f(int, int = 2); n) { int f(int = 1, int); } }
void loop(int n) { for (int f(int, int = 2); n; n = 0) { int f(int = 1, int); } }
int call(int n) {
  if (int h(int, int = 2); n) {
    int h(int = 1, int);
    return h();
  }
  return 0;
}
