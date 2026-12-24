// Closures that capture a `const` object by copy (WP-6272). The capture has
// the declared type of the object, so the closure has a `const` member. A
// closure with a capture has a deleted copy assignment operator and no move
// assignment operator ([expr.prim.lambda.closure]/13), so only the class of
// the captured object decides here, unlike in an ordinary class with a
// `const` member (trivially-copyable-const-member.cpp).
#include <utility>

struct Triv { int i; };
struct Assign {
  int i;
  Assign(int i) : i(i) {}
  Assign(const Assign &) = default;
  Assign &operator=(const Assign &o) { i = o.i; return *this; }
};
struct Holds { Assign a; };
struct AssignDel { int i; AssignDel(const AssignDel &) = default; AssignDel &operator=(const AssignDel &) = delete; };

template <class T> auto by_copy(const T &x) { return [x] { return &x; }; }
template <class T> auto mutably(const T &x) { return [x]() mutable { return &x; }; }
template <class T> auto init(const T &x) { return [y = x] { return &y; }; }
template <class T, bool Want> void check() {
  using A = decltype(by_copy(std::declval<const T &>()));
  using B = decltype(mutably(std::declval<const T &>()));
  using C = decltype(init(std::declval<const T &>()));
  struct D { A a; };
  static_assert(__is_trivially_copyable(A) == Want, "[x], const x");
  static_assert(__is_trivially_copyable(B) == Want, "[x] mutable, const x");
  static_assert(__is_trivially_copyable(C) == Want, "[y = x]: y is not const");
  static_assert(__is_trivially_copyable(D) == Want, "a class that holds the closure");
  static_assert(!__is_assignable(A &, const A &), "deleted");
#ifdef __clang__
  // Asking for the assignment does not change the answer.
  static_assert(__is_trivially_copyable(A) == Want, "again");
#endif
}
template void check<int, true>();
template void check<Triv, true>();
template void check<AssignDel, true>();
template void check<Assign, false>();
template void check<Holds, false>();
template void check<std::pair<int, int>, false>();
