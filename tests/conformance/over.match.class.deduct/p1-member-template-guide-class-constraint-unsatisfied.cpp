// [over.match.class.deduct]/1, [temp.constr.decl]/3: the class template's
// constraint removes each kind of implicit guide of a member class
// template, also where only the enclosing argument decides it.
//@ std: c++20
//@ expect: compile-fail
//@ diag: 23:11 error "no viable constructor or deduction guide for deduction of template arguments of 'M<Z>::Def'"
//@ diag: 24:12 error "no viable constructor or deduction guide for deduction of template arguments of 'M<Z>::DefT'"
//@ diag: 25:11 error "no viable constructor or deduction guide for deduction of template arguments of 'M<Z>::Agg'"
//@ diag: 26:12 error "no viable constructor or deduction guide for deduction of template arguments of 'M<Z>::Ctor'"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class T, class O> concept Of = sizeof(O) == 1;
template <class O> struct M {
  template <class T = Y> requires(sizeof(O) == 1) struct Def {};
  template <Of<O> T = Y> struct DefT {};
  template <class T> requires(sizeof(O) == 1) struct Agg { T t; };
  template <class T> requires(sizeof(O) == 1) struct Ctor { Ctor(T); };
};
M<Y>::Def a1;
M<Y>::DefT a2;
M<Y>::Agg a3{Z()};
M<Y>::Ctor a4(Z{});
M<Z>::Def b1;
M<Z>::DefT b2;
M<Z>::Agg b3{Y()};
M<Z>::Ctor b4(Y{});
