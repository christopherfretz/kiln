// WP-4533 ([namespace.def.general], [dcl.attr.deprecated]): attributes
// after a simple namespace name still appertain to that opening.
//@ expect: compile-ok
//@ args: -Wpedantic
//@ strict-diags
//@ skip(clang): clang 19 omits the placement warning, and clang 22 rejects the syntax
//@ diag: 10:14 warning "an attribute list cannot appear here"
//@ diag: 11:22 warning "'l2' is deprecated: old namespace"
//@ diag: 10:16 note "'l2' has been explicitly marked deprecated here"
namespace l2 [[deprecated("old namespace")]] { int b; }
int use() { return l2::b; }
