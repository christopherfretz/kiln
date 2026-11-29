// [expr.prim.lambda.closure]/9: converting a captureless generic lambda whose
// trailing requires-clause is not satisfied to a function pointer fails
// constraint satisfaction on the conversion function template (WP-3718).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:9 error "no viable conversion from '(lambda at "
//@ diag: 16:12 note "candidate template ignored: constraints not satisfied [with U = int]"
//@ diag: 16:38 note "because 'int' does not satisfy 'Big'"
//@ diag: 14:34 note "because 'sizeof(int) > 100' (4 > 100) evaluated to false"
//@ diag: 21:9 error "no viable conversion from '(lambda at "
//@ diag: 23:15 note "in instantiation of function template specialization 'g<long long>' requested here"
//@ diag: 20:12 note "candidate template ignored: constraints not satisfied [with U = int]"
//@ diag: 20:39 note "because 'sizeof(int) > sizeof(long long)' (4 > 8) evaluated to false"
template <class U> concept Big = sizeof(U) > 100;
void f() {
  auto l = []<class U>(U u) requires Big<U> { return u; };
  int (*fp)(int) = l;
}
template <class T> void g() {
  auto l = []<class U>(U u) requires (sizeof(U) > sizeof(T)) { return u; };
  int (*fp)(int) = l;
}
template void g<long long>();
