// [over.match.class.deduct]/1, /3, [dcl.fct.spec]/3 (WP-3794):
// copy-initialization and copy-list-initialization reject a synthesized
// deduction guide whose substituted value-dependent `explicit(bool)`
// evaluates to true.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 17:4 error "selected an explicit deduction guide for copy-list-initialization"
//@ diag: 24:3 error "no viable constructor or deduction guide for deduction of template arguments of 'H'"
//@ diag: 25:3 error "selected an explicit constructor for copy-list-initialization"
//@ diag: 34:4 error "explicit"
//@ diag: 39:6 error "selected an explicit constructor for copy-list-initialization"
//@ diag: 48:11 error "no viable constructor or deduction guide for deduction of template arguments of 'O<int>::I'"
namespace alias_true_copy {
template <class T> struct G { constexpr G(T) {} };
template <class U> explicit(sizeof(U) > 0) G(U) -> G<long>;
template <class T> using GA = G<T>;
GA gl = {1.0};
}

namespace implicit_ctor_true {
template <class T> struct H {
  constexpr explicit(sizeof(T) > 0) H(T) {}
};
H h = 1;
H hl = {1};
}

namespace implicit_ctor_tmpl_true {
template <class T> struct W { T t; };
template <class T> struct HP {
  HP(T);
  template <class... A> explicit(sizeof...(A) == 0) HP(W<T>, A...);
};
HP vl = {W<int>{}};
template <class T> struct HP_T {
  HP_T(T);
  template <class... A> explicit(sizeof(T) > 0) HP_T(W<T>, A...);
};
HP_T vlt = {W<int>{}};
}

namespace member_enclosing_true {
template <class T> struct O {
  template <class V> struct I {
    explicit(sizeof(T) > 1) I(V);
  };
};
O<int>::I a = 1;
}
