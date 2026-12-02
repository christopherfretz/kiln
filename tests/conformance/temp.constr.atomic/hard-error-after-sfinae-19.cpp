// [temp.constr.atomic]/3: a non-bool or non-constant atomic constraint is a
// NoSFINAE hard error reported immediately even when first checked inside a
// requires-expression / SFINAE context. Under clang 19, hard-error
// satisfaction results are not cached, so subsequent uses re-check and emit
// the diagnostic again with their own instantiation notes (compare
// hard-error-after-sfinae.cpp for clang 22).
//@ requires: clang<22
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 57:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 58:52 note "while checking constraint satisfaction for template 'S<int>' required here"
//@ diag: 58:43 note "in instantiation of requirement here"
//@ diag: 58:32 note "while substituting template arguments into constraint expression here"
//@ diag: 59:16 note "while checking the satisfaction of concept 'CS<int>' requested here"
//@ diag: 57:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 60:1 note "while checking constraint satisfaction for template 'S<int>' required here"
//@ diag: 57:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 61:19 note "while checking constraint satisfaction for template 'S<int>' required here"
//@ diag: 63:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 64:52 note "while checking constraint satisfaction for template 'A<int>' required here"
//@ diag: 64:43 note "in instantiation of requirement here"
//@ diag: 64:32 note "while substituting template arguments into constraint expression here"
//@ diag: 65:16 note "while checking the satisfaction of concept 'CA<int>' requested here"
//@ diag: 63:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 66:1 note "while checking constraint satisfaction for template 'A<int>' required here"
//@ diag: 68:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 69:43 note "while checking constraint satisfaction for template 'V<int>' required here"
//@ diag: 69:43 note "in instantiation of requirement here"
//@ diag: 69:32 note "while substituting template arguments into constraint expression here"
//@ diag: 70:16 note "while checking the satisfaction of concept 'CV<int>' requested here"
//@ diag: 68:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 71:9 note "while checking constraint satisfaction for template 'V<int>' required here"
//@ diag: 74:29 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 75:53 note "while checking constraint satisfaction for template 'S2<int>' required here"
//@ diag: 75:44 note "in instantiation of requirement here"
//@ diag: 75:33 note "while substituting template arguments into constraint expression here"
//@ diag: 76:16 note "while checking the satisfaction of concept 'CS2<int>' requested here"
//@ diag: 74:29 note "read of non-const variable 'non_const' is not allowed in a constant expression"
//@ diag: 73:5 note "declared here"
//@ diag: 74:29 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 77:1 note "while checking constraint satisfaction for template 'S2<int>' required here"
//@ diag: 74:29 note "read of non-const variable 'non_const' is not allowed in a constant expression"
//@ diag: 73:5 note "declared here"
//@ diag: 80:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 82:52 note "while checking constraint satisfaction for function 'f' required here"
//@ diag: 82:43 note "in instantiation of requirement here"
//@ diag: 82:32 note "while substituting template arguments into constraint expression here"
//@ diag: 83:16 note "while checking the satisfaction of concept 'CW<int>' requested here"
//@ diag: 80:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 84:30 note "while checking constraint satisfaction for function 'f' required here"
//@ diag: 86:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 87:1 note "while checking constraint satisfaction for template 'S3<int>' required here"
//@ diag: 86:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 88:1 note "while checking constraint satisfaction for template 'S3<int>' required here"

template<class T> requires (T{}) struct S {};
template<class T> concept CS = requires { typename S<T>; };
static_assert(!CS<int>);
S<int> s;
int use_in_fn() { S<int> local; return local.x; }

template<class T> requires (T{}) using A = T;
template<class T> concept CA = requires { typename A<T>; };
static_assert(!CA<int>);
A<int> a;

template<class T> requires (T{}) int V = 1;
template<class T> concept CV = requires { V<T>; };
static_assert(!CV<int>);
int v = V<int>;

int non_const = 1;
template<class T> requires (non_const == 1) struct S2 {};
template<class T> concept CS2 = requires { typename S2<T>; };
static_assert(!CS2<int>);
S2<int> s2;

template<class T> struct Wrap {
  static void f() requires (T{}) {}
};
template<class T> concept CW = requires { Wrap<T>::f(); };
static_assert(!CW<int>);
void use_wrap() { Wrap<int>::f(); }

template<class T> requires (T{}) struct S3 {};
S3<int> s3a;
S3<int> s3b;
