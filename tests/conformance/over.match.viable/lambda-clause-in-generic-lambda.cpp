// [over.match.viable]/3: a lambda in a generic lambda in a constraint, with a
// requires-clause that names the generic lambda's parameters: it has a value
// when the generic lambda is called. (Clang 19 checks it before that and
// reports "substitution into constraint expression resulted in a non-constant
// expression"; docs/status/deviations.md.)
//@ std: c++20
//@ requires: clang>=22
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
struct Yes { char x[4]; };
struct No { char x[9]; };
#define ROW(f, ...)                                                            \
  template <class T> Yes f(T *) requires (__VA_ARGS__(T{}));                   \
  template <class T> No f(const T *);                                          \
  static_assert(sizeof(f((S *)nullptr)) == 4);                                 \
  static_assert(sizeof(f((N *)nullptr)) == 9)
#define CALL(...) [](T *) requires (__VA_ARGS__) { return 1; }((T *)nullptr)

ROW(parameter, [](auto t) { return requires { CALL(decltype(t)::v); }; });
ROW(template_parameter, []<class U>(U) { return requires { CALL(U::v); }; });
ROW(disjunction, [](auto t) { return requires { CALL(sizeof(t) == 2 || decltype(t)::v); }; });
ROW(only_outer, [](auto t) { return requires { CALL(T::v); }; });
ROW(both, [](auto t) { return requires { CALL(T::v && decltype(t)::v); }; });
ROW(negated, [](auto t) { return !requires { CALL(!decltype(t)::v); }; });
ROW(nested, [](auto t) { return requires { requires requires { CALL(decltype(t)::v); }; }; });
ROW(requires_parameter, [](auto t) { return requires(decltype(t) q) { CALL(decltype(q)::v); }; });
ROW(variable, [](auto t) { decltype(t) w; return requires { CALL(decltype(w)::v); }; });
ROW(alias, [](auto t) { using W = decltype(t); return requires { CALL(W::v); }; });
ROW(conversion, [](auto t) { return requires { static_cast<int (*)(T *)>([](T *) requires (decltype(t)::v) { return 1; }); }; });
ROW(in_lambda, [](auto t) { return [] { return requires { CALL(decltype(t)::v); }; }(); });
ROW(in_generic_lambda, [](auto t) { return [](auto) { return requires { CALL(decltype(t)::v); }; }(0); });
ROW(second_parameter, [](auto t) { return [](auto u) { return requires { CALL(decltype(u)::v); }; }(t); });

int main() {}
