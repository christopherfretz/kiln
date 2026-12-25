// [temp.friend]/1.4 in a class template (WP-4031, WP-5992): a qualified
// friend with a dependent type that names no specialization of a function
// template is diagnosed in each specialization of the class, and one whose
// type depends on nothing at the definition, without an instantiation, for
// a namespace qualifier as for a class.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 49:22 error "friend declaration of 'pointer' does not match any declaration in namespace 'acme'"
//@ diag: 31:24 note "candidate template ignored"
//@ diag: 50:23 error "friend declaration of 'ret' does not match any declaration in namespace 'acme'"
//@ diag: 32:24 note "candidate template ignored"
//@ diag: 51:17 error "friend declaration of 'pointer' does not match any declaration in 'C'"
//@ diag: 36:26 note "candidate template ignored"
//@ diag: 52:18 error "friend declaration of 'ret' does not match any declaration in 'C'"
//@ diag: 37:26 note "candidate template ignored"
//@ diag: 40:22 error "friend declaration of 'pointer' does not match any declaration in namespace 'acme'"
//@ diag: 54:16 note "in instantiation of template class 'NoMatch<int>' requested here"
//@ diag: 31:24 note "candidate template ignored"
//@ diag: 43:23 error "friend declaration of 'ret' does not match any declaration in namespace 'acme'"
//@ diag: 55:16 note "in instantiation of template class 'Ret<int>' requested here"
//@ diag: 32:24 note "candidate template ignored"
//@ diag: 46:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 56:16 note "in instantiation of template class 'Throws<int>' requested here"
//@ diag: 46:22 note "previous declaration is here"
//@ diag: 40:22 error "friend declaration of 'pointer' does not match any declaration in namespace 'acme'"
//@ diag: 57:16 note "in instantiation of template class 'NoMatch<long>' requested here"
//@ diag: 31:24 note "candidate template ignored"
struct A {};
namespace acme {
template <class T> int pointer(T *);
template <class T> int ret(T &);
template <class T> int throws(T &);
} // namespace acme
struct C {
  template <class T> int pointer(T *);
  template <class T> int ret(T &);
};
template <class U> class NoMatch {
  friend int ::acme::pointer(NoMatch &);
};
template <class U> class Ret {
  friend long ::acme::ret(Ret &);
};
template <class U> class Throws {
  friend int ::acme::throws(Throws &) noexcept;
};
template <class U> class NonDependent {
  friend int ::acme::pointer(A &);
  friend long ::acme::ret(A &);
  friend int C::pointer(A &);
  friend long C::ret(A &);
};
template class NoMatch<int>;
template class Ret<int>;
template class Throws<int>;
template class NoMatch<long>;
