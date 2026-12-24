// C99 6.5.2.5p3 [GNU], [expr.prim.req.general]: limit WP-6307. A compound
// literal of dependent type, written directly in a `requires` in a local class
// of a function template or generic lambda, with an initializer that is not
// constant. kiln takes the place for the inside of a function and answers 7.
// clang takes it for file scope, where the initializer must be constant, and
// answers 2: clang 19 always, clang 22 when the first use is at namespace
// scope. GCC 16.1 answers 7. Before WP-5944 kiln answered 2, because it did not
// find `M`. Each function has one place of first use, which decides for clang.
// The second place again, against clang 22:
// enum-compound-literal-in-requires-from-function.cpp.
//@ std: c++20
//@ skip(clang): clang rejects a literal in `requires` with an initializer that is not constant (WP-6307)
//@ expect: compile-ok
template <class T> struct S { T &m; };

// First use at namespace scope.
template <class T> constexpr int class_at_namespace() {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int pointer_at_namespace() {
  struct A { enum M { X = 1, Y = requires(M *p) { (M *){p}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int param_at_namespace() {
  struct A { enum M { X = 1, Y = requires(T &u, M &) { (T){u}; } ? 7 : 2 }; };
  return A::Y;
}
constexpr auto lambda_at_namespace = [](auto x) {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return int(A::Y);
};
static_assert(class_at_namespace<int>() == 7);
static_assert(pointer_at_namespace<int>() == 7);
static_assert(param_at_namespace<int>() == 7);
static_assert(lambda_at_namespace(1) == 7);

// First use in a function.
template <class T> constexpr int class_in_function() {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int pointer_in_function() {
  struct A { enum M { X = 1, Y = requires(M *p) { (M *){p}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int param_in_function() {
  struct A { enum M { X = 1, Y = requires(T &u, M &) { (T){u}; } ? 7 : 2 }; };
  return A::Y;
}
constexpr auto lambda_in_function = [](auto x) {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return int(A::Y);
};
void use() {
  static_assert(class_in_function<int>() == 7);
  static_assert(pointer_in_function<int>() == 7);
  static_assert(param_in_function<int>() == 7);
  static_assert(lambda_in_function(1) == 7);
}
