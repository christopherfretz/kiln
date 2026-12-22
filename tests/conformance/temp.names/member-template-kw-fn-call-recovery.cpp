// [temp.names]/5: passing `template_kw` through function-base call recovery
// (`fn.template m2<int>(1)`) produces clang's non-template diagnostic rather
// than a missing-member error (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ diag: 13:30 error "'m2' following the 'template' keyword does not refer to a template"
//@ diag: 12:5 note "declared as a non-template here"

struct S { int m; };
S fn();
int m2(int);
int c() { return fn.template m2<int>(1); }
