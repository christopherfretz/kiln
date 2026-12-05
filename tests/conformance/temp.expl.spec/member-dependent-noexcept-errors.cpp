// WP-4614, [except.spec]: the resolved member's exception specification
// still has to agree with the explicit specialization's specification.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++20
//@ diag: 14:25 error "'f' is missing exception specification 'noexcept(sizeof(long) > 1)'"
//@ diag: 13:34 note "previous declaration is here"
//@ diag: 15:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 13:34 note "previous declaration is here"
//@ diag: 18:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 17:44 note "previous declaration is here"

template<class T> struct H { int f() noexcept(sizeof(T)>1); };
template<> int H<long>::f() { return 3; }
template<> int H<char>::f() noexcept { return 4; }

template<class T> struct K { constexpr int f() noexcept(sizeof(T)>1); };
template<> int K<long>::f() noexcept(false) { return 5; }
