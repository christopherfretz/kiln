// [namespace.udecl], [basic.scope.scope]: the target of a `using_if_exists`
// that names nothing conflicts with a variable, function, class or typedef of
// its scope, in either order, at namespace scope, in a function and in a
// template, where the definition is diagnosed and the instantiation is not
// again. Repeating it is no conflict, nor is a namespace alias before it, as
// in clang; the other exceptions are in spec/sema.md (WP-6501).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 45:7 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 44:3 note "target of using declaration"
//@ diag: 44:12 note "using declaration"
//@ diag: 50:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 50:3 note "target of using declaration"
//@ diag: 49:7 note "conflicting declaration"
//@ diag: 55:7 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 54:3 note "target of using declaration"
//@ diag: 54:12 note "using declaration"
//@ diag: 60:3 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 59:3 note "target of using declaration"
//@ diag: 59:12 note "using declaration"
//@ diag: 62:15 error "redefinition of 'b' as different kind of symbol"
//@ diag: 61:12 note "previous definition is here"
//@ diag: 67:7 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 66:3 note "target of using declaration"
//@ diag: 66:12 note "using declaration"
//@ diag: 72:7 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 71:3 note "target of using declaration"
//@ diag: 71:12 note "using declaration"
//@ diag: 74:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 74:3 note "target of using declaration"
//@ diag: 73:10 note "conflicting declaration"
//@ diag: 78:5 error "declaration conflicts with target of using declaration already in scope"
//@ diag: 77:1 note "target of using declaration"
//@ diag: 77:10 note "using declaration"
//@ diag: 80:10 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 80:1 note "target of using declaration"
//@ diag: 79:5 note "conflicting declaration"
//@ diag: 84:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 81:19 note "target of using declaration"
//@ diag: 83:3 note "conflicting declaration"
namespace d {}
#define IF_EXISTS __attribute__((using_if_exists))
template <class T> int after(T) {
  using d::a IF_EXISTS;
  int a = 5;
  return 1;
}
template <class T> int before(T) {
  int b = 5;
  using d::b IF_EXISTS;
  return 1;
}
template <class T> int function(T) {
  using d::a IF_EXISTS;
  int a(int);
  return 1;
}
template <class T> int type(T) {
  using d::a IF_EXISTS;
  struct a {};
  using d::b IF_EXISTS;
  typedef int b;
  return 1;
}
template <class T> int never(T) {
  using d::a IF_EXISTS;
  int a = 5;
  return 1;
}
int plain() {
  using d::a IF_EXISTS;
  int a = 5;
  struct b {};
  using d::b IF_EXISTS;
  return 1;
}
using d::a IF_EXISTS;
int a(int);
int b;
using d::b IF_EXISTS;
namespace e { int c; }
template <class T> int two(T) {
  using d::c IF_EXISTS;
  using e::c;
  return 1;
}
template <class T> int valid(T) {
  using d::c IF_EXISTS;
  using d::c IF_EXISTS;
  { int c = 1; return c; }
}
int not_found() {
  namespace c = e;
  using d::c IF_EXISTS;
  return 1;
}
namespace d {
int a;
int b;
int c;
}
int use() { return after(1) + before(1) + function(1) + type(1) + two(1) + valid(1) + after('a'); }
