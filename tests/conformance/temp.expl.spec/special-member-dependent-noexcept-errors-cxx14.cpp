// WP-4620, [except.spec]: compare the selected member's exception specification.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++14
//@ diag: 17:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 13:3 note "previous declaration is here"
//@ diag: 18:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 14:3 note "previous declaration is here"
//@ diag: 19:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 15:3 note "previous declaration is here"

template<class T> struct H {
  H() noexcept(sizeof(T)>1);
  ~H() noexcept(sizeof(T)>1);
  operator int() noexcept(sizeof(T)>1);
};
template<> H<long>::H() noexcept(false) {}
template<> H<long>::~H() noexcept(false) {}
template<> H<long>::operator int() noexcept(false) { return 1; }
