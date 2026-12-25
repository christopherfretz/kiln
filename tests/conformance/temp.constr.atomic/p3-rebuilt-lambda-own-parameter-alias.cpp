// [temp.constr.atomic]/3: as p3-rebuilt-lambda-own-parameter-run.cpp, with the
// generic lambda in an alias template. kiln took the constraint in `same` and
// `next` for false whatever the argument, with no diagnostic, and rejected
// `call` (WP-5697). Checked only: kiln cannot yet mangle
// the lambda in `call` (WP-5843).
//@ std: c++20
//@ skip(clang): clang 22 gives the second specialization of `same` and of `next` the answer of the first, so two assertions fail; each assertion passes when it is the only one; clang 19 agrees with kiln
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
template <class P> concept Two = sizeof(P) == 2;
template <bool B> struct Bool {
  static constexpr bool value = B;
};

// `q` has the outer argument's type, then the next one's.
template <class T> using same = Bool<noexcept([]<class X>(X) noexcept(requires { [](auto q) requires Two<decltype(q)> {}(X()); }) {}(T()))>;
static_assert(!same<S<1>>::value);
static_assert(same<S<2>>::value);
template <class T> using next = Bool<noexcept([]<class X>(X) noexcept(requires { [](auto q) requires Two<decltype(q)> {}(typename X::next()); }) {}(T()))>;
static_assert(next<S<1>>::value);
static_assert(!next<S<2>>::value);
// The type of the call.
template <class T> using call = decltype([]<class X>(X) noexcept(noexcept([](auto q) requires Two<decltype(q)> {}(X()))) { return S<5>(); }(T()));
static_assert(sizeof(call<S<2>>) == 5);
