// [temp.pre]/6, [dcl.fct]/22: an abbreviated function template (a
// placeholder parameter type, no `template` keyword) in `extern "C"` is
// a template with C language linkage: "templates must have C++ linkage"
// at the start of its declaration (clang 22; clang 19 reports it without
// a location), noting the `extern "C"`.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ strict-diags
//@ diag: 16:14 error "templates must have C++ linkage"
//@ diag: 16:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 18:19 error "templates must have C++ linkage"
//@ diag: 17:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 20:28 error "templates must have C++ linkage"
//@ diag: 20:15 note "extern \"C\" language linkage specification begins here"
extern "C" { void abbr(auto x); }
extern "C" {
struct S { int m; int mf(const auto &x) { return x; } };
}
namespace N { extern "C" { void abbr2(int, auto...); } }
