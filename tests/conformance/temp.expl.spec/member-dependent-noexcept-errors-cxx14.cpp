// WP-4614, [except.spec]: before C++17 the exception specification is
// outside function type identity, but the specialization must agree.
//@ expect: compile-fail
//@ strict-diags
//@ std: c++14
//@ diag: 12:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 11:34 note "previous declaration is here"
//@ diag: 13:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 11:34 note "previous declaration is here"

template<class T> struct H { int f() noexcept(sizeof(T)>1); };
template<> int H<long>::f() noexcept(false) { return 3; }
template<> int H<char>::f() noexcept { return 4; }
