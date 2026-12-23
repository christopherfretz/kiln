// [class.compare.secondary]/2: `(x <=> y) @ 0` is looked up from the class, so
// an operator that takes a comparison category and int and is declared after
// the class is not found. kiln and clang 22 and 19 take the defaulted
// comparison as usable; g++ 14 finds the later operator and deletes it. One
// declared before the class is found by all (category-operator-declared.cpp)
// (WP-5610).
//@ expect: compile-ok
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
struct M {
  std::strong_ordering operator<=>(const M&) const;
  bool operator<(const M&) const = default;
};
struct F {
  std::strong_ordering operator<=>(const F&) const;
  friend bool operator<(const F&, const F&) = default;
};
template <class T> struct A {
  std::strong_ordering operator<=>(const A&) const;
  bool operator<(const A&) const = default;
};
bool operator<(std::strong_ordering, int) = delete;
template <class T> concept less = requires(const T& a) { a < a; };
static_assert(less<M> && less<F> && less<A<int>>);
