// [temp.constr.atomic]/3: a hard error in a requires-clause (parse-time
// non-bool atomic constraint dropped by the parser, or instantiation-time
// hard error while checking a class/alias/variable template's constraints)
// does not emit a redundant follow-on "no matching function" or "constraints
// not satisfied for ... template" error, matching clang 19 and clang 22.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 27:41 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 28:49 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 29:50 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 31:32 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 36:38 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 41:30 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 42:1 note "while checking constraint satisfaction for template 'S<int>' required here"
//@ diag: 44:30 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 45:1 note "while checking constraint satisfaction for template 'S2<int>' required here"
//@ diag: 44:30 note "read of non-const variable 'non_const' is not allowed in a constant expression"
//@ diag: 43:5 note "declared here"
//@ diag: 46:30 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 47:1 note "while checking constraint satisfaction for template 'A<int>' required here"
//@ diag: 48:30 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 49:9 note "while checking constraint satisfaction for template 'V<int>' required here"

// Parse-time non-bool trailing requires-clauses: calling the function or
// generic lambda produces no follow-on "no matching function" error.
template <class T> void f1(T) requires (1) {}
template <class T> void f2(T) requires (true && 1) {}
template <class T> void f3(T) requires (false || 1) {}
void test_calls() {
  auto l1 = [](auto) requires (1) { return 1; };
  f1(0);
  f2(0);
  f3(0);
  l1(0);
  auto l2 = []<class T>(T) requires (1) { return 1; };
  l2(0);
}

// Instantiation-time hard errors on class, alias, and variable templates.
template <class T> requires (T{}) struct S {};
S<int> s;
int non_const = 1;
template <class T> requires (non_const == 1) struct S2 {};
S2<int> s2;
template <class T> requires (T{}) using A = T;
A<int> a;
template <class T> requires (T{}) int V = 1;
int v = V<int>;
