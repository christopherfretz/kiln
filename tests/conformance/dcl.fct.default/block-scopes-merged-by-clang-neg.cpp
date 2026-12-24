// [dcl.fct.default]/4: two calls that need the default argument of another
// scope. clang accepts both: it merges the declarations of all blocks of an
// instantiated body when their type is dependent and no declaration of the
// function precedes the template, and it takes an init-statement and the block
// under it as one scope. GCC rejects both. Each note names the declaration of
// the call's own scope. See docs/status/deviations.md.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19 and 22 merge the default arguments of these scopes
//@ diag: 19:14 error "too few arguments to function call, expected 1, have 0"
//@ diag: 22:14 note "in instantiation of function template specialization 'instantiated<int>' requested here"
//@ diag: 18:9 note "'g' declared here"
//@ diag: 26:14 error "too few arguments to function call, expected 1, have 0"
//@ diag: 25:9 note "'h' declared here"
template <class T> int instantiated() {
  { int g(T = 1); }
  {
    int g(T);
    return g();
  }
}
template int instantiated<int>();
int condition(int n) {
  if (int h(int = 2); n) {
    int h(int);
    return h();
  }
  return 0;
}
