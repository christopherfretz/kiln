// A using-enum-declaration of a dependent splice is ill-formed
// ([enum.udecl]/1): the operand's `E` has its dependent entry, and there
// is no `using-decl` entry, since no name is written there but the
// operand's (WP-5560, spec/ast.md §18.4.1).
//@ expect: compile-fail
//@ written-refs: reflect-operand-using-enum.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
//@ strict-diags
//@ diag: 15:14 error "'[:...:]' is not an enumerated type"
//@ diag: 16:10 error "use of undeclared identifier 'E1'"
template <int N> struct Bq { enum E { E1 = 1 }; };
template <class T> int g(T t) {
  using enum [: ^^Bq<sizeof(t)>::E :];
  return E1;
}
int z = g(1);
