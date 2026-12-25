// A trait in a generic lambda, itself in a default member initializer that
// the computation of an exception specification instantiates: the error is
// one of the trait's own operation, no matter that such a computation
// surrounds the template, and is diagnosed (WP-5832).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(gcc): g++ gives no diagnostic while the lambda's call operator is not instantiated
//@ diag: 14:69 error "incomplete type 'Incomplete' used in type trait expression"
//@ diag: 14:60 note "while substituting into a lambda expression here"
//@ diag: 14:27 note "in instantiation of default member initializer 'Holder<Incomplete>::k' requested here"
//@ diag: 16:19 note "in evaluation of exception specification for 'Holder<Incomplete>::Holder' needed here"
//@ diag: 15:8 note "forward declaration of 'Incomplete'"
template <class U> struct Holder { int k = sizeof([](auto) { return __is_nothrow_constructible(U); }); };
struct Incomplete;
bool b = noexcept(Holder<Incomplete>());
