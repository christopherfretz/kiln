// C99 6.5.2.5p3 [GNU], [expr.prim.req.general]: limit WP-6307. A compound
// literal in a `requires` in an enumerator's value, inside a function body (a
// lambda's body too), with an initializer that is not constant. The type need
// not be dependent, and the literal may be part of another operand. kiln takes
// the place for the inside of a function and answers 7. clang takes it for file
// scope, where the initializer must be constant, and answers 2: clang 19
// always, clang 22 when the first use is at namespace scope. GCC 16.1 answers
// 7. Before WP-5944 kiln answered 2 in all of these, because it did not find
// `M`. Each function has one place of first use, which decides for clang 22.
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

// Types that are not dependent.
template <class T> constexpr int void_pointer() {
  struct A { enum M { X = 1, Y = requires(M *p) { (void *){p}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int boolean() {
  struct A { enum M { X = 1, Y = requires(M *p) { (bool){p == p}; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int fixed_to_int() {
  struct A { enum M : int { X = 1, Y = requires(M &r) { (int){r}; } ? 7 : 2 }; };
  return A::Y;
}
static_assert(void_pointer<int>() == 7 && boolean<int>() == 7 && fixed_to_int<int>() == 7);

// The literal as a part of another operand.
template <class T> void take(T);
template <class T> constexpr int in_sizeof() {
  struct A { enum M { X = 1, Y = requires(M &r) { sizeof((S<M>){r}); } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int in_member() {
  struct A { enum M { X = 1, Y = requires(M &r) { ((S<M>){r}).m; } ? 7 : 2 }; };
  return A::Y;
}
template <class T> constexpr int in_argument() {
  struct A { enum M { X = 1, Y = requires(M &r) { take((S<M>){r}); } ? 7 : 2 }; };
  return A::Y;
}
static_assert(in_sizeof<int>() == 7 && in_member<int>() == 7 && in_argument<int>() == 7);

// Other places inside a function body.
template <class T> struct Class {
  int member = [] {
    struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
    return int(A::Y);
  }();
  int constructed;
  constexpr Class() : constructed(0) {
    struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
    constructed = A::Y;
  }
  static constexpr int block() {
    enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 };
    return Y;
  }
  static constexpr int local() {
    struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
    return A::Y;
  }
  friend constexpr int friend_function(Class) {
    struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
    return A::Y;
  }
};
static_assert(Class<int>{}.member == 7 && Class<int>{}.constructed == 7);
static_assert(Class<int>::block() == 7 && Class<int>::local() == 7);
static_assert(friend_function(Class<int>{}) == 7);
template <class T> constexpr int default_argument(T, int v = [] {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return int(A::Y);
}()) { return v; }
template <class T> constexpr int variable = [] {
  struct A { enum M { X = 1, Y = requires(M &r) { (S<M>){r}; } ? 7 : 2 }; };
  return int(A::Y);
}();
static_assert(default_argument(1) == 7 && variable<int> == 7);
