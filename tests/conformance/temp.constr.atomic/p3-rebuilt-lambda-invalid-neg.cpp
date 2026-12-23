// [temp.constr.atomic]/3: invalid programs with a constrained lambda in the
// declarator of a generic lambda or a member template. kiln accepted the first
// and the last, where it read the inner argument for `X`, and answered the
// second with an internal error (WP-5697).
// `spec`: the constraint is false for X = S<2>, so the lambda's call operator is
// not a candidate ([over.match.viable]/3) and the call is ill-formed; the
// exception specification is no immediate context.
// `member`: the constraint is false for U = int, and there is no other overload.
// `using_member`: the constraint is true for X = S<2>, so the operator is the
// better candidate and its return type is deduced from a body that names a class
// member in a using-declaration at block scope ([namespace.udecl]/8).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang 19 and 22 crash on `spec`; 22 accepts `member`
//@ diag: 40:84 error "no matching function for call to object"
//@ diag: 40:51 note "in instantiation of exception specification for 'operator()<S<2>>' requested here"
//@ diag: 41:10 note "in instantiation of variable template specialization 'spec<S<1>>' requested here"
//@ diag: 40:84 note "candidate template ignored: constraints not satisfied [with auto:1 = int]"
//@ diag: 40:102 note "because 'sizeof(S<2>) == 4' (2 == 4) evaluated to false"
//@ diag: 46:9 error "no matching function for call to 'member'"
//@ diag: 44:34 note "candidate template ignored: substitution failure [with U = int]: no matching function for call to object"
//@ diag: 48:143 error "using declaration cannot refer to class member"
//@ diag: 48:132 note "while substituting into a lambda expression here"
//@ diag: 48:56 note "while substituting deduced template arguments into function template 'operator()' [with X = S<2>]"
//@ diag: 49:9 note "in instantiation of variable template specialization 'using_member<S<1>>' requested here"
//@ diag: 48:56 error "no matching function for call to object"
//@ diag: 49:9 note "in instantiation of variable template specialization 'using_member<S<1>>' requested here"
//@ diag: 48:56 note "candidate template ignored: substitution failure [with X = S<2>]"
template <int N> struct S {
  char c[N];
  static void sf();
  using next = S<N + 1>;
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

template <class T> constexpr bool spec = noexcept([]<class X>(X *) noexcept(sizeof([](auto) requires(sizeof(X) == 4) { return S<7>(); }(0)) == 7) { return 0; }((typename T::next *)nullptr));
bool a = spec<S<1>>;

template <class T> struct A {
  template <class U> static auto member(U u) -> decltype([]() requires(sizeof(U) == 1) { return U(); }()) { return u; }
};
int b = A<int>::member(3);

template <class T> constexpr int using_member = sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires(sizeof(X) == 2) { using X::sf; return 1; }, [](const void *) { return S<9>(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
int c = using_member<S<1>>;
