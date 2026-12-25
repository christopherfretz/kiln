// [namespace.udecl], [temp.res.general]: a typedef-name of the template's own
// type and a using-declaration of a class conflict only in an instantiation
// where the type is another one; clang and GCC accept that one too (WP-6501).
//@ skip(clang): clang accepts the conflict in f<int>
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:12 error "target of using declaration conflicts with declaration already in scope"
//@ diag: 18:13 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 11:22 note "target of using declaration"
//@ diag: 13:13 note "conflicting declaration"
namespace d { struct K {}; }
template <class T> int f(T) {
  typedef T K;
  using d::K;
  return 1;
}
int same = f(d::K{});
int other = f(1);
