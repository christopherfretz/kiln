// [temp.dep.constexpr]/5, [expr.const] (WP-5147): `&t` of a templated
// `thread_local` variable is not value-dependent, since its evaluation
// fails (an object with thread storage duration is no permitted result of a
// constant expression): the template argument is rejected in the
// definition, as clang 19 and 22 do, not per specialization like the
// address of a templated `static` variable.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ xfail(gcc): checks the argument only when the template is instantiated
//@ diag: 16:61 error "non-type template argument is not a constant expression"
//@ diag: 17:61 error "non-type template argument is not a constant expression"
template <int *> struct X { static int *get(); };
template <int &> struct R { static int *get(); };
template <class T> int *s1() { static int s; return X<&s>::get(); }
template <class T> int *t1() { thread_local int t; return X<&t>::get(); }
template <class T> int *t2() { thread_local int t; return R<t>::get(); }
