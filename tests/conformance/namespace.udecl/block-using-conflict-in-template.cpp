// [namespace.udecl]: a block-scope using-declaration of a template that
// conflicts with another declaration of its block is diagnosed once, at the
// definition; the instantiations, with no target or with those that remain,
// add nothing (WP-6501).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 24:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 17:5 note "target of using declaration"
//@ diag: 23:7 note "conflicting declaration"
//@ diag: 29:5 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 18:5 note "target of using declaration"
//@ diag: 28:12 note "using declaration"
//@ diag: 34:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 19:5 note "target of using declaration"
//@ diag: 33:7 note "conflicting declaration"
namespace d {
int v;
int w;
int o(int);
int o(long);
}
template <class T> int all(T t) {
  int v = 0;
  using d::v;
  return t;
}
template <class T> int after(T t) {
  using d::w;
  T w = 0;
  return t;
}
template <class T> int some(T t) {
  int o(int);
  using d::o;
  return t;
}
namespace d {
int o(char);
}
int use() { return all(1) + all('a') + after(1) + some(1) + some('a'); }
