// [except.spec]/13, [temp.friend]/1 (WP-4234a):
// A friend declaration naming a function template specialization instantiates
// the specialization's exception specification before friendship is granted
// (and compares its own late-parsed noexcept-specifier once replayed at the
// end of the class). Only `h<int, X>` is befriended, so `h<double, X>` is also
// an access error when used.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 34:63 error "'s' is a private member of 'X'"
//@ diag: 35:47 note "in instantiation of exception specification for 'h<int, X>' requested here"
//@ diag: 35:32 note "declared private here"
//@ diag: 34:63 error "'s' is a private member of 'X'"
//@ diag: 37:24 note "in instantiation of exception specification for 'h<double, X>' requested here"
//@ diag: 35:32 note "declared private here"
//@ diag: 40:64 error "'s' is a private member of 'X2'"
//@ diag: 41:48 note "in instantiation of exception specification for 'h2<int, X2>' requested here"
//@ diag: 41:33 note "declared private here"
//@ diag: 44:64 error "'s' is a private member of 'X3'"
//@ diag: 45:48 note "in instantiation of exception specification for 'h3<int, X3>' requested here"
//@ diag: 45:33 note "declared private here"
//@ diag: 45:48 error "exception specification in declaration does not match previous declaration"
//@ diag: 45:48 note "previous declaration is here"
//@ diag: 49:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 49:25 note "previous declaration is here"
//@ diag: 52:62 error "'s' is a private member of 'Q'"
//@ diag: 53:50 note "in instantiation of exception specification for 'a<Q>' requested here"
//@ diag: 53:32 note "declared private here"
//@ diag: 56:64 error "'s' is a private member of 'X5<int>'"
//@ diag: 57:67 note "in instantiation of exception specification for 'h5<int, X5<int>>' requested here"
//@ diag: 58:9 note "in instantiation of template class 'X5<int>' requested here"
//@ diag: 57:52 note "declared private here"

template <class T, class U> void h(T, U) noexcept(noexcept(U::s)) {}
struct X { private: static int s; friend void h<int, X>(int, X) noexcept(noexcept(X::s)); };
static_assert(noexcept(h(1, X{})));
static_assert(noexcept(h(1.0, X{})));

// Declaration-only variant (no calls).
template <class T, class U> void h2(T, U) noexcept(noexcept(U::s)) {}
struct X2 { private: static int s; friend void h2<int, X2>(int, X2) noexcept(noexcept(X2::s)); };

// Mismatched exception-spec on friend specialization redeclaration.
template <class T, class U> void h3(T, U) noexcept(noexcept(U::s)) {}
struct X3 { private: static int s; friend void h3<int, X3>(int, X3) noexcept(false); };

// Late-parsed mismatched exception-spec referencing a later member.
template <class T> void h4(T) noexcept(true) {}
struct X4 { friend void h4<int>(int) noexcept(X4::v); static constexpr bool v = false; };

// Qualified member function template specialization friend.
struct S { template <class T> void a(T) noexcept(noexcept(T::s)) {} };
struct Q { private: static int s; friend void S::a<Q>(Q) noexcept(noexcept(Q::s)); };

// Class-template friend specialization with late-parsed noexcept.
template <class T, class U> void h5(T, U) noexcept(noexcept(U::s)) {}
template <class Z> struct X5 { private: static int s; friend void h5<int, X5>(int, X5) noexcept(noexcept(X5::s)); };
X5<int> x5;

// Positive twin: template already befriended before specialization friend.
template <class T, class U> void h_ok(T, U) noexcept(noexcept(U::s)) {}
struct XOk {
  private: static int s;
  template <class T, class U> friend void h_ok(T, U) noexcept(noexcept(U::s));
  friend void h_ok<int, XOk>(int, XOk) noexcept(noexcept(XOk::s));
};
static_assert(noexcept(h_ok(1, XOk{})));
static_assert(noexcept(h_ok(1.0, XOk{})));
