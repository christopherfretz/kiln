// [temp.names]/5: erroneous pointer and array object expressions before
// `->template` still diagnose a non-template member name at parse time,
// matching clang 19 (clang 22 diagnoses `'template' keyword not permitted
// here` on an error-dependent cast instead) (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ requires: clang<22
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 19:56 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 17:16 note "declared as a non-template here"
//@ diag: 19:34 error "use of undeclared identifier 'undeclared'"
//@ diag: 20:57 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 17:16 note "declared as a non-template here"
//@ diag: 20:35 error "use of undeclared identifier 'undeclared'"

struct S { int m; };
using SA = S[2];
int d() { return static_cast<S*>(undeclared)->template m<int>(1); }
int e() { return static_cast<SA&>(undeclared)->template m<int>(1); }
