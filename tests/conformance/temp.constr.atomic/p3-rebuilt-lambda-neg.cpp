// [temp.constr.atomic]/3: a constraint of a generic lambda in the declarator
// of another one that is not satisfied is diagnosed as any other, with the
// argument of the level it names: `X` is S<2>, `Q` is S<3> (WP-5697).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 read S<3> for X in `middle`; then 22 accepts `inner` and 19 crashes
//@ diag: 25:88 error "no matching function for call to object of type"
//@ diag: 25:53 note "in instantiation of exception specification for 'operator()<S<2>>' requested here"
//@ diag: 27:10 note "in instantiation of variable template specialization 'middle<S<1>>' requested here"
//@ diag: 25:88 note "constraints not satisfied [with Q = S<3>]"
//@ diag: 25:114 note "sizeof(S<2>)"
//@ diag: 24:33 note "because '2 == 0' (2 == 0) evaluated to false"
//@ diag: 26:87 error "no matching function for call to object of type"
//@ diag: 26:52 note "in instantiation of exception specification for 'operator()<S<2>>' requested here"
//@ diag: 28:10 note "in instantiation of variable template specialization 'inner<S<1>>' requested here"
//@ diag: 26:87 note "constraints not satisfied [with Q = S<3>]"
//@ diag: 26:113 note "sizeof(S<3>)"
//@ diag: 24:33 note "because '3 == 0' (3 == 0) evaluated to false"
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <int N> concept Zero = N == 0;
template <class T> constexpr bool middle = noexcept([]<class X>(X *) noexcept(noexcept([]<class Q>(Q *) requires Zero<sizeof(X)> { return 1; }((typename X::next *)nullptr))) { return 0; }((typename T::next *)nullptr));
template <class T> constexpr bool inner = noexcept([]<class X>(X *) noexcept(noexcept([]<class Q>(Q *) requires Zero<sizeof(Q)> { return 1; }((typename X::next *)nullptr))) { return 0; }((typename T::next *)nullptr));
bool a = middle<S<1>>;
bool b = inner<S<1>>;
