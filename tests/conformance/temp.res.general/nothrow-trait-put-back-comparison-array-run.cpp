// A defaulted comparison whose definition is put back, because the error of a
// trait's operand is met inside it, leaves the variables of the discarded body
// behind: the loop variable of an array member, the result of each `<=>`. No
// statement declares them, so they are retired (spec/ast.md 5.1;
// KILN_VERIFY_HELD_VARS, which the test runner sets, reported them), and the
// next use defines the operator again (WP-5832).
//@ std: c++20
//@ expect: run
//@ skip(clang): clang gives the error at the template's definition, where no diagnostic is required
//@ stdout: 2 6 1 2 6 1
#include <compare>
extern "C" int printf(const char *, ...);
int n;
template <class U> struct Eq {
  bool operator==(const Eq &) const noexcept(sizeof(U) == 4) { ++n; return true; }
};
template <class U> struct Order {
  std::strong_ordering operator<=>(const Order &) const noexcept(sizeof(U) == 4) {
    ++n;
    return std::strong_ordering::equal;
  }
  bool operator==(const Order &) const = default;
};
template <class U> struct EqArray {
  Eq<U> e[2];
  bool operator==(const EqArray &) const = default;
};
template <class U> struct EqArray2 {
  Eq<U> e[2][3];
  bool operator==(const EqArray2 &) const = default;
};
template <class U> struct EqMember {
  Eq<U> e;
  bool operator==(const EqMember &) const = default;
};
template <class U> struct OrderArray {
  Order<U> e[2];
  std::strong_ordering operator<=>(const OrderArray &) const = default;
};
template <class U> struct OrderArray2 {
  Order<U> e[2][3];
  std::strong_ordering operator<=>(const OrderArray2 &) const = default;
};
template <class U> struct OrderMember {
  Order<U> e;
  auto operator<=>(const OrderMember &) const = default;
};
template <class T> struct Equal { int k = T() == T(); };
template <class T> struct Compare { int k = (T() <=> T()) == 0; };

struct Later;
template <template <class> class A, class T> struct Holder { A<T> a; };
template <class T> int f() {
  return __is_nothrow_constructible(Holder<Equal, EqArray<Later>>) +
         __is_nothrow_constructible(Holder<Equal, EqArray2<Later>>) +
         __is_nothrow_constructible(Holder<Equal, EqMember<Later>>) +
         __is_nothrow_constructible(Holder<Compare, OrderArray<Later>>) +
         __is_nothrow_constructible(Holder<Compare, OrderArray2<Later>>) +
         __is_nothrow_constructible(Holder<Compare, OrderMember<Later>>);
}
struct Later { int i; };

template <class M> int calls() {
  n = 0;
  M m;
  return m.k == 1 ? n : -1;
}
int main() {
  printf("%d %d %d %d %d %d\n", calls<Equal<EqArray<Later>>>(), calls<Equal<EqArray2<Later>>>(),
         calls<Equal<EqMember<Later>>>(), calls<Compare<OrderArray<Later>>>(),
         calls<Compare<OrderArray2<Later>>>(), calls<Compare<OrderMember<Later>>>());
}
