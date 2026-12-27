// [dcl.constexpr]/1: a friend declaration that does not name a function
// template specialization is an ordinary redeclaration: a function, a
// function template, a member of a class or of a class template
// specialization, a member template and a constructor agree on `constexpr`
// and `consteval` (clang 19/22; GCC 13/14/16 check no friend members).
// A friend that names a specialization does not
// (friend-spec-constexpr-keeps-template-run.cpp). WP-5928.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(gcc): GCC 13/14/16 do not compare a friend member's constexpr specifier
//@ diag: 45:14 error "non-constexpr declaration of 'f' follows constexpr declaration"
//@ diag: 31:15 note "previous declaration is here"
//@ diag: 46:24 error "constexpr declaration of 'plain' follows non-constexpr declaration"
//@ diag: 32:5 note "previous declaration is here"
//@ diag: 47:14 error "non-constexpr declaration of 'now' follows consteval declaration"
//@ diag: 33:15 note "previous declaration is here"
//@ diag: 48:33 error "non-constexpr declaration of 't' follows constexpr declaration"
//@ diag: 34:34 note "previous declaration is here"
//@ diag: 49:33 error "non-constexpr declaration of 'tnow' follows consteval declaration"
//@ diag: 35:34 note "previous declaration is here"
//@ diag: 50:13 error "non-constexpr declaration of 'B' follows constexpr declaration"
//@ diag: 37:13 note "previous declaration is here"
//@ diag: 51:17 error "non-constexpr declaration of 'm' follows constexpr declaration"
//@ diag: 38:17 note "previous declaration is here"
//@ diag: 52:36 error "non-constexpr declaration of 'mt' follows constexpr declaration"
//@ diag: 39:36 note "previous declaration is here"
//@ diag: 53:22 error "non-constexpr declaration of 'm' follows constexpr declaration"
//@ diag: 42:17 note "previous declaration is here"

constexpr int f(int);
int plain(int);
consteval int now(int);
template <class T> constexpr int t(T);
template <class T> consteval int tnow(T);
struct B {
  constexpr B(int) {}
  constexpr int m(int) { return 1; }
  template <class T> constexpr int mt(T) { return 1; }
};
template <class T> struct C {
  constexpr int m(int) { return 1; }
};
struct Ordinary {
  friend int f(int);
  friend constexpr int plain(int);
  friend int now(int);
  template <class T> friend int t(T);
  template <class T> friend int tnow(T);
  friend B::B(int);
  friend int B::m(int);
  template <class T> friend int B::mt(T);
  friend int C<int>::m(int);
};
