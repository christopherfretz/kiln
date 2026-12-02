// Dependent operator selecting a namespace-scope operator template must keep
// `ord_key = winner_key` (the FunctionTemplate) rather than stepping through
// `instantiated_from` to the template's pattern FunctionDecl, which would
// produce `routes=incomplete`; while an instantiated block-scope operator
// declaration (whose pattern's semantic context is a function) still projects
// to its pattern declaration (WP-3927).
//@ std: c++20
//@ written-refs: dependent-operator-template-routes.refs

namespace N {
  template <class T> struct X {};
  template <class T> bool operator<(X<T>, X<T>) { return false; }
  template <class T> bool c(T a) { return a < a; }
  bool u() { return c(X<int>{}); }
}

struct B { int v; };
template <class T> bool op_after(T a, T b) {
  bool operator==(T, T);
  return a == b;
}
template bool op_after<B>(B, B);
bool operator==(B a, B b) { return a.v == b.v; }

struct C { int v; };
bool operator==(C a, C b) { return a.v == b.v; }
template <class T> bool op_before(T a, T b) {
  bool operator==(T, T);
  return a == b;
}
template bool op_before<C>(C, C);
