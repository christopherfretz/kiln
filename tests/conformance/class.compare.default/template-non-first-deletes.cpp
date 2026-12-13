// [dcl.fct.def.default]/5: an out-of-line explicitly defaulted comparison
// operator of a class template that would be implicitly defined as deleted is
// ill-formed at the out-of-line definition (both for a subobject without
// operator== and for a reference member) (WP-4977).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang checks FD == getCanonicalDecl() on the specialization and synthesizes the deleted body instead
//@ strict-diags
//@ diag: 21:31 error "defaulting this equality comparison operator would delete it after its first declaration"
//@ diag: 22:43 note "in instantiation of member function 'F<int>::operator==' requested here"
//@ diag: 18:8 note "defaulted 'operator==' is implicitly deleted because there is no viable 'operator==' for member 'm'"
//@ diag: 28:33 error "defaulting this equality comparison operator would delete it after its first declaration"
//@ diag: 29:49 note "in instantiation of member function 'Ref<int>::operator==' requested here"
//@ diag: 25:6 note "defaulted 'operator==' is implicitly deleted because class 'Ref<int>' has a reference member"

struct NoEq {};
template <class T> struct F {
  NoEq m;
  bool operator==(const F &) const;
};
template <class T> bool F<T>::operator==(const F &) const = default;
bool use_f(F<int> a, F<int> b) { return a == b; }

template <class T> struct Ref {
  T &r;
  bool operator==(const Ref &) const;
};
template <class T> bool Ref<T>::operator==(const Ref &) const = default;
bool use_ref(Ref<int> a, Ref<int> b) { return a == b; }
