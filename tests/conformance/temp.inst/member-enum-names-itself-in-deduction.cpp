// [temp.inst]/3, [temp.deduct.general]/8: the enumeration being instantiated
// as an explicit template argument in one of its enumerators' values, valid
// in the substituted return type. WP-5944.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
template <class E> auto size(int) -> decltype(E(0), 3);
template <class E> auto size(...) -> char;
template <class T> struct A {
  enum M : int { X = 1, Overload = sizeof(size<M>(0)) };
};
static_assert(A<int>::Overload == sizeof(int));
