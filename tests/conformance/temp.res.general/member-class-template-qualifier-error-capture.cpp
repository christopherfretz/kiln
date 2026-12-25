// An error in the qualifier of a member class template in a lambda capture is
// reported once, with nothing for the rest of the capture.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang reports the rest of the capture list too
//@ diag: 10:47 error "use of undeclared identifier 'nope'"
struct Z {};
template <class O> struct M { template <class T> struct G { T t; G(T); }; };
template <class Q> int h(Z x) { return [y = M<nope>::G{x}] { return 0; }(); }
