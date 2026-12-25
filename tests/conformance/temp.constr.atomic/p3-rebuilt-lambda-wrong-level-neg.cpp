// [temp.constr.atomic]/3, [over.match.viable]/3: the constraint of the inner
// lambda names `X`, the parameter of the generic lambda around it, whose
// argument is S<2>. It is false, so the call is ill-formed. kiln read the inner
// lambda's own argument, S<3>, and accepted both; clang 19 and 22 still do.
// g++ 13.3, 14.2 and 16.1 reject both (WP-5697, docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19 and 22 read S<3> for X and accept both
//@ diag: 22:91 error "no matching function for call to object of type"
//@ diag: 22:58 note "in instantiation of exception specification for 'operator()<S<2>>' requested here"
//@ diag: 24:10 note "in instantiation of variable template specialization 'in_noexcept<S<1>>' requested here"
//@ diag: 22:91 note "candidate template ignored: constraints not satisfied [with Q = S<3>]"
//@ diag: 22:117 note "because 'sizeof(S<2>) == 3' (2 == 3) evaluated to false"
//@ diag: 23:53 error "no matching function for call to object of type"
//@ diag: 25:9 note "in instantiation of variable template specialization 'in_return<S<1>>' requested here"
//@ diag: 23:53 note "candidate template ignored: substitution failure [with X = S<2>]: no matching function for call to object of type"
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <class T> constexpr bool in_noexcept = noexcept([]<class X>(X *) noexcept(sizeof([]<class Q>(Q *) requires(sizeof(X) == 3) { return S<7>(); }((typename X::next *)nullptr)) == 7) { return 0; }((typename T::next *)nullptr));
template <class T> constexpr int in_return = sizeof([]<class X>(X *) -> S<sizeof([]<class Q>(Q *) requires(sizeof(X) == 3) { return S<7>(); }((typename X::next *)nullptr))> { return {}; }((typename T::next *)nullptr));
bool a = in_noexcept<S<1>>;
int b = in_return<S<1>>;
