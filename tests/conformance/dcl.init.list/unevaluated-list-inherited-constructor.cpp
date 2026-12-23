// [class.inhctor.init], [expr.const]/21-22: a constexpr inheriting
// constructor that a braced-init-list names is defined, in a template
// definition too (WP-5599).
//@ expect: compile-ok
//@ std: c++20
struct B { int x; constexpr B(int) : x(5) {} };
struct S : B { using B::B; };
template <int N> struct BT { int x; constexpr BT(int) : x(N) {} };
template <int N> struct ST : BT<N> { using BT<N>::BT; };
int n1 = sizeof(char{S(1).x});
template <class Z> int un() {
  int a[char{S(2).x}];
  return sizeof(char{S(1).x}) + sizeof(char{ST<5>(1).x});
}
template int un<int>();
