// [temp.constr.atomic]/3: a non-bool or non-constant atomic constraint is a
// NoSFINAE hard error reported immediately even when first checked inside a
// requires-expression / SFINAE context. Under clang 22, the hard-error
// satisfaction result is cached once diagnosed so subsequent uses (including
// inside a function body) emit no duplicate diagnostic (compare
// hard-error-after-sfinae-19.cpp for clang 19).
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 41:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 42:52 note "while checking constraint satisfaction for template 'S<int>' required here"
//@ diag: 42:43 note "in instantiation of requirement here"
//@ diag: 42:32 note "while substituting template arguments into constraint expression here"
//@ diag: 43:16 note "while checking the satisfaction of concept 'CS<int>' requested here"
//@ diag: 47:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 48:52 note "while checking constraint satisfaction for template 'A<int>' required here"
//@ diag: 48:43 note "in instantiation of requirement here"
//@ diag: 48:32 note "while substituting template arguments into constraint expression here"
//@ diag: 49:16 note "while checking the satisfaction of concept 'CA<int>' requested here"
//@ diag: 52:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 53:43 note "while checking constraint satisfaction for template 'V<int>' required here"
//@ diag: 53:43 note "in instantiation of requirement here"
//@ diag: 53:32 note "while substituting template arguments into constraint expression here"
//@ diag: 54:16 note "while checking the satisfaction of concept 'CV<int>' requested here"
//@ diag: 58:29 error "substitution into constraint expression resulted in a non-constant expression"
//@ diag: 59:53 note "while checking constraint satisfaction for template 'S2<int>' required here"
//@ diag: 59:44 note "in instantiation of requirement here"
//@ diag: 59:33 note "while substituting template arguments into constraint expression here"
//@ diag: 60:16 note "while checking the satisfaction of concept 'CS2<int>' requested here"
//@ diag: 58:29 note "read of non-const variable 'non_const' is not allowed in a constant expression"
//@ diag: 57:5 note "declared here"
//@ diag: 64:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 66:52 note "while checking constraint satisfaction for function 'f' required here"
//@ diag: 66:43 note "in instantiation of requirement here"
//@ diag: 66:32 note "while substituting template arguments into constraint expression here"
//@ diag: 67:16 note "while checking the satisfaction of concept 'CW<int>' requested here"
//@ diag: 70:29 error "atomic constraint must be of type 'bool' (found 'int')"
//@ diag: 71:1 note "while checking constraint satisfaction for template 'S3<int>' required here"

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
