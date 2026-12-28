// [temp.friend]/8-9, [dcl.fct.default]/4, [except.spec]/4 (WP-5992, WP-5928):
// a qualified friend that names a specialization of a namespace's function
// template by its type has no default argument and no trailing
// requires-clause, and its exception specification matches the
// specialization's: in a class, in a class template that is not
// instantiated, and, where its type depends on the template parameter, in
// the instantiation. The access of a namespace's function is not asked for.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 40:22 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 40:22 note "previous declaration is here"
//@ diag: 41:46 error "non-templated function cannot have a requires clause"
//@ diag: 42:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 42:22 note "previous declaration is here"
//@ diag: 43:22 error "'no_throw<int>' is missing exception specification 'noexcept'"
//@ diag: 43:22 note "previous declaration is here"
//@ diag: 46:22 error "friend declaration specifying a default argument must be the only declaration"
//@ diag: 46:22 note "previous declaration is here"
//@ diag: 47:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 48:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 48:22 note "previous declaration is here"
//@ diag: 49:22 error "'no_throw<int>' is missing exception specification 'noexcept'"
//@ diag: 49:22 note "previous declaration is here"
//@ diag: 50:22 error "friend declaration specifying a default argument must be a definition"
//@ diag: 51:3 error "non-template friend declaration with a requires clause must be a definition"
//@ diag: 54:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 63:16 note "in instantiation of template class 'Dependent<int>' requested here"
//@ diag: 54:22 note "previous declaration is here"
//@ diag: 55:22 error "'no_throw<int *>' is missing exception specification 'noexcept'"
//@ diag: 55:22 note "previous declaration is here"
//@ diag: 58:22 error "'may_throw' is missing exception specification 'noexcept'"
//@ diag: 64:16 note "in instantiation of template class 'Later<int>' requested here"
//@ diag: 61:5 note "previous declaration is here"
namespace acme {
template <class T> int may_throw(T);
template <class T> int no_throw(T) noexcept;
} // namespace acme
class S {
  friend int ::acme::may_throw(int = 1);
  friend int ::acme::may_throw(int) requires true;
  friend int ::acme::may_throw(int) noexcept;
  friend int ::acme::no_throw(int);
};
template <class U> class NotInstantiated {
  friend int ::acme::may_throw(long = 1);
  friend int ::acme::may_throw(int) requires true;
  friend int ::acme::may_throw(int) noexcept;
  friend int ::acme::no_throw(int);
  friend int ::acme::may_throw(U = 1);
  friend int ::acme::may_throw(U) requires true;
};
template <class U> class Dependent {
  friend int ::acme::may_throw(U *) noexcept;
  friend int ::acme::no_throw(U *);
};
template <class U> class Later {
  friend int ::acme::may_throw(int);
};
namespace acme {
int may_throw(int) noexcept;
}
template class Dependent<int>;
template class Later<int>;
