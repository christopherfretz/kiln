// [temp.deduct.type]/20, example E. Deducing a value type for bare
// auto cannot match the type int& of E's constant template parameter.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): Clang rejects the call with a constant-expression substitution note
//@ diag: 14:3 error "no matching function for call to 'f'"
//@ diag: 11:23 note "deduced non-type template argument does not have the same type as the corresponding template parameter ('int &' vs 'auto')"

template<int &> struct E;
template<auto x> void f(E<x> *);
int v;
void g(E<v> *bp) {
  f(bp);
}
