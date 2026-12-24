// [except.spec]/4, [class.mem.general]/10 (WP-5992): a qualified friend of a
// class template whose type depends on nothing names a specialization of a
// namespace's function template where it is written; its `noexcept` that
// depends on the class's parameter is compared in each specialization of the
// class, there with the function that the friend names by then.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang rejects a dependent specification at the definition, whatever its value
//@ skip(gcc): GCC 13/14/16 do not compare these with the template's specialization, but the friends of two specializations of the class with each other
//@ diag: 28:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 39:16 note "in instantiation of template class 'S<int>' requested here"
//@ diag: 28:22 note "previous declaration is here"
//@ diag: 29:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 29:22 note "previous declaration is here"
//@ diag: 32:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 41:16 note "in instantiation of template class 'Later<int>' requested here"
//@ diag: 36:5 note "previous declaration is here"
//@ diag: 33:22 error "exception specification in declaration does not match previous declaration"
//@ diag: 33:22 note "previous declaration is here"
namespace acme {
template <class T> int may_throw(T);
template <class T> int no_throw(T) noexcept;
template <class T> int changes(T);
template <class T> int partial(T) noexcept;
} // namespace acme
template <class U> class S {
  friend int ::acme::may_throw(int) noexcept(sizeof(U) == 4);
  friend int ::acme::no_throw(int) noexcept(sizeof(U) == 1);
};
template <class U> class Later {
  friend int ::acme::changes(int) noexcept(sizeof(U) == 1);
  friend int ::acme::partial(int *) noexcept(sizeof(U) == 4);
};
namespace acme {
int changes(int) noexcept;
template <class T> int partial(T *);
}
template class S<int>;
template class S<char>;
template class Later<int>;
template class Later<char>;
