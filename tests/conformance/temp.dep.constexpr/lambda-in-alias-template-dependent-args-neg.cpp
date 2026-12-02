// [temp.alias]/2, [temp.dep.constexpr]/2, [temp.arg.nontype]/1: a
// lambda-expression in an alias template's template argument is not
// evaluated while the alias's arguments are dependent (WP-3860, with
// lambda-in-alias-template-dependent-args.cpp): the definition of g is
// valid. Its instantiation substitutes a type whose lambda call is not a
// constant expression, and that is the error.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:34 error "non-type template argument is not a constant expression"
//@ diag: 24:38 note "in instantiation of template type alias 'Bad' requested here"
//@ diag: 26:19 note "in instantiation of function template specialization 'g<NotConstexpr>' requested here"
//@ diag: 22:46 note "non-constexpr function 'f' cannot be used in a constant expression"
//@ diag: 22:34 note "in call to"
//@ diag: 20:15 note "declared here"
template <bool V, class T> struct A {
  static constexpr bool value = V;
};
struct NotConstexpr {
  static bool f();
};
template <class T> using Bad = A<[] { return T::f(); }(), T>;

template <class T> bool g() { return Bad<T>::value; }

bool h() { return g<NotConstexpr>(); }
