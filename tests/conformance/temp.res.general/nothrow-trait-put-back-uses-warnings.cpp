// Pins a limit, not a choice (WP-5832, to be corrected by WP-6458): warnings
// from the definition of an implicit member that a held error put back
// (nothrow-trait-put-back-run.cpp). An inheriting constructor that nothing
// uses afterwards stays marked as used, so it counts as a used inline function
// without a definition. A deprecated implicit copy assignment operator is
// reported by the definition that was put back and again by the real one.
// g++ gives no warning for the first and one for the second.
//@ std: c++20
//@ args: -Wdeprecated-copy
//@ expect: compile-ok
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): other warnings
//@ strict-diags
//@ diag: 35:54 warning "definition of implicit copy assignment operator for 'S<Later>' is deprecated"
//@ diag: 36:52 note "in implicit copy assignment operator for 'S<Later>' first required here"
//@ diag: 37:21 note "in evaluation of exception specification for 'R<Later>::R' needed here"
//@ diag: 38:37 note "in evaluation of exception specification for 'Z::Z' needed here"
//@ diag: 36:27 note "in instantiation of default member initializer 'R<Later>::k' requested here"
//@ diag: 35:54 warning "definition of implicit copy assignment operator for 'S<Later>' is deprecated"
//@ diag: 41:41 note "in implicit copy assignment operator for 'S<Later>' first required here"
//@ diag: 27:51 warning "inline function 'Inherits<Later>::B' is not defined"
//@ diag: 28:40 note "used here"
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
struct Later;

struct B { B(int) noexcept; };
template <class U> struct Inherits : B { using B::B; Q<U> q; };
template <class U> struct P { int k = (Inherits<U>(1), 1); };
struct Y { P<Later> p; };
template <class T> int f() { return __is_nothrow_constructible(Y); }

template <class T> T &obj();
template <class U> struct Assign { Assign &operator=(const Assign &) noexcept(sizeof(U) == 4); };
struct X { X(); X(const X &) noexcept; X &operator=(const X &) noexcept(false); };
template <class U> struct S { X x; Assign<U> a; S(); S(const S &); };
template <class U> struct R { int k = (obj<S<U>>() = obj<S<U>>(), 1); };
struct Z { R<Later> r; };
template <class T> int g() { return __is_nothrow_constructible(Z); }

struct Later { int i; };
void copy(S<Later> &a, S<Later> &b) { a = b; }
