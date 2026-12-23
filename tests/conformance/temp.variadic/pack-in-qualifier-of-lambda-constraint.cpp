// [temp.variadic]/5, /8: a lambda whose requires-clause names a pack only in
// the qualifier of a dependent name contains that pack, so an expansion
// around the lambda substitutes its element in the clause.
//@ std: c++20
struct S {
  static constexpr bool v = true;
  static constexpr bool w() { return true; }
  template <class> static constexpr bool x = true;
  template <class> static constexpr bool y() { return true; }
  struct in { static constexpr bool v = true; };
};
struct N {
  static constexpr bool v = false;
  static constexpr bool w() { return false; }
  template <class> static constexpr bool x = false;
  template <class> static constexpr bool y() { return false; }
  struct in { static constexpr bool v = false; };
};
template <class T> struct W { static constexpr bool v = T::v; };
struct M { template <class T> static constexpr bool z = T::v; };

#define CHECK(name, ...)                                                       \
  template <class... Ts> concept name = ((requires {                           \
    [](Ts *) requires (__VA_ARGS__) {}((Ts *)nullptr);                         \
  }) && ...);                                                                  \
  static_assert(name<>);                                                       \
  static_assert(name<S, S>);                                                   \
  static_assert(!name<S, N>);                                                  \
  static_assert(!name<N, S>)

CHECK(Variable, Ts::v);
CHECK(Call, Ts::w());
CHECK(TemplateId, Ts::template x<int>);
CHECK(TemplateIdCall, Ts::template y<int>());
CHECK(NestedClass, Ts::in::v);
CHECK(ClassTemplate, W<Ts>::v);
CHECK(Argument, M::z<Ts>);
CHECK(Decltype, decltype(Ts{})::v);
CHECK(MemberAccess, Ts{}.Ts::v);
CHECK(Operand, !(Ts::v == false));
CHECK(Requirement, requires { requires Ts::v; });

// An argument of a member template of another dependent type.
template <class U, class... Ts> concept Second = ((requires {
  [](Ts *) requires (U::template z<Ts>) {}((Ts *)nullptr);
}) && ...);
static_assert(Second<M, S, S>);
static_assert(!Second<M, S, N>);

// In a function body and in a generic lambda.
template <class... Ts> constexpr int body() {
  return (([](Ts *) requires (Ts::v) { return 1; }((Ts *)nullptr) + ...));
}
static_assert(body<S, S, S>() == 3);
template <class... Ts> constexpr int generic() {
  return ([](auto) requires (Ts::v) { return 1; }((Ts *)nullptr) + ...);
}
static_assert(generic<S, S>() == 2);
template <class... Ts> constexpr bool callable() {
  return (requires { [](auto) requires (Ts::v) {}(0); } && ...);
}
static_assert(callable<S, S>());
static_assert(!callable<S, N>());

int main() {}
