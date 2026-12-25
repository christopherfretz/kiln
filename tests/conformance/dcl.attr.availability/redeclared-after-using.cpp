// [namespace.udecl]/9 note 4: an attribute a redeclaration adds belongs to
// the entity: a function made `unavailable`, `deprecated` or `nodiscard`
// after the using-declaration that names it is so when found through the
// using-declaration, as in GCC. clang 22 and 19 diagnose none of the
// three (WP-5941).
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang does not see an attribute added after the using-declaration
//@ diag: 27:14 error "'gone' is unavailable"
//@ diag: 20:34 note "'gone' has been explicitly marked unavailable here"
//@ diag: 28:11 warning "'old' is deprecated"
//@ diag: 21:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 29:3 warning "ignoring return value of function declared with 'nodiscard' attribute"
// clang-format off
namespace p { int gone(int); int gone(long); int old(int); int keep(int); }
namespace q { using p::gone; using p::old; using p::keep; }
namespace p {


__attribute__((unavailable)) int gone(int);
[[deprecated]] int old(int);
[[nodiscard]] int keep(int);
}
int use() {


  int a = q::gone(0);
  a += q::old(0);
  q::keep(0);
  return a;
}
