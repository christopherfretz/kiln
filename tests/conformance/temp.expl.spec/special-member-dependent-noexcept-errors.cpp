// WP-4620, [except.spec]: compare the selected member's exception specification.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 23:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 19:3 note "previous declaration is here"
//@ diag: 24:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 20:3 note "previous declaration is here"
//@ diag: 25:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 21:3 note "previous declaration is here"
//@ diag: 27:20 error "'H' is missing exception specification 'noexcept(sizeof(int) > 1)'"
//@ diag: 19:3 note "previous declaration is here"
//@ diag: 28:20 error "'operator int' is missing exception specification 'noexcept(sizeof(int) > 1)'"
//@ diag: 21:3 note "previous declaration is here"
//@ diag: 29:21 error "exception specification in declaration does not match previous declaration"
//@ diag: 20:3 note "previous declaration is here"

template<class T> struct H {
  H() noexcept(sizeof(T)>1);
  ~H() noexcept(sizeof(T)>1);
  operator int() noexcept(sizeof(T)>1);
};
template<> H<long>::H() noexcept(false) {}
template<> H<long>::~H() noexcept(false) {}
template<> H<long>::operator int() noexcept(false) { return 1; }

template<> H<int>::H() {}
template<> H<int>::operator int() { return 2; }
template<> H<char>::~H() {}
