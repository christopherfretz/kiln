// [over.match.viable]/3: a local class of a statement expression (a GNU
// extension) in the requires-clause of a generic lambda. The clause of its
// member is checked when the lambda's clause is: nothing instantiates the
// lambda's pattern again.
//@ std: c++20
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
#define CHECK(...)                                                             \
  ({                                                                           \
    struct L {                                                                 \
      static constexpr bool f(int) requires (__VA_ARGS__) { return true; }     \
      static constexpr bool f(...) { return false; }                           \
    };                                                                         \
    L::f(0);                                                                   \
  })
#define CHOICE(d)                                                              \
  static_assert(d((S *)nullptr) == 4);                                         \
  static_assert(d((N *)nullptr) == 9)
#define CALL(l)                                                                \
  if constexpr (requires { l(0); })                                            \
    return l(0);                                                               \
  else                                                                         \
    return 9

template <class T> constexpr int lambda(T *) {
  auto l = []<class U>(U) requires (CHECK(T::v)) { return 4; };
  CALL(l);
}
CHOICE(lambda);

template <class T> constexpr int both_parameters(T *) {
  auto l = []<class U>(U) requires (CHECK(T::v && (sizeof(U) > 1))) { return 4; };
  CALL(l);
}
CHOICE(both_parameters);

template <class T> struct M {
  static constexpr int member() {
    auto l = []<class U>(U) requires (CHECK(T::v)) { return 4; };
    CALL(l);
  }
  template <class V> static constexpr int member_template(V) {
    auto l = []<class U>(U) requires (CHECK(T::v)) { return 4; };
    CALL(l);
  }
};
template <class T> constexpr int in_member(T *) { return M<T>::member(); }
template <class T> constexpr int in_member_template(T *) { return M<T>::member_template(0); }
CHOICE(in_member);
CHOICE(in_member_template);

template <class T> constexpr int nested(T *) {
  return [](auto) {
    auto l = []<class U>(U) requires (CHECK(T::v)) { return 4; };
    CALL(l);
  }(0);
}
CHOICE(nested);

template <class T> constexpr int nested_twice(T *) {
  return []<class W>(W) {
    return []<class V>(V) {
      auto l = []<class U>(U) requires (CHECK(T::v)) { return 4; };
      CALL(l);
    }(0);
  }(0);
}
CHOICE(nested_twice);

// The clause of a lambda called in the clause of another.
template <class T> constexpr int clause_in_clause(T *) {
  auto l = []<class U>(U)
             requires (requires { []<class V>(V) requires (CHECK(T::v)) {}(0); })
           { return 4; };
  CALL(l);
}
CHOICE(clause_in_clause);

// Without a template around the lambda.
template <class L> constexpr bool callable = requires (L l) { l(0); };
constexpr int no_template() {
  auto s = []<class U>(U) requires (CHECK(S::v)) {};
  auto n = []<class U>(U) requires (CHECK(N::v)) {};
  static_assert(callable<decltype(s)>);
  static_assert(!callable<decltype(n)>);
  return 0;
}
