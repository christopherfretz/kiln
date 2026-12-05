// WP-4533: a trailing namespace attribute applies with default warnings.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 22 rejects the position
//@ diag: 9:24 warning "'old' is deprecated"
//@ diag: 8:17 note "'old' has been explicitly marked deprecated here"
namespace old [[deprecated]] { int value; }
int read() { return old::value; }
