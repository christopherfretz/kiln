// C99 6.5.2.5p3 [GNU], [expr.prim.req.general]: the part of
// enum-compound-literal-in-requires.cpp (WP-6307) where clang 22 and kiln
// agree: the first use of each function is in a function. clang 19 answers 2.
//@ std: c++20
//@ requires: clang>=22
//@ expect: compile-ok
template <class T> struct S { T &m; };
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
