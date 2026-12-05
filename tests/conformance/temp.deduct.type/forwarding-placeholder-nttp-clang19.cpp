// Clang 19 and GCC collapse auto&& when deduction reads a template-id's
// argument type. Clang 22 compares the reference constructors.
//@ std: c++20
//@ requires: clang<22
//@ oracle: gcc

int value;
template<auto&& Ref> struct Forward {};
template<auto&& Ref> constexpr bool deduced(Forward<Ref>) {
  return __is_same(decltype(Ref), int&);
}
static_assert(deduced(Forward<value>{}));

template<class> struct Select;
template<auto&& Ref> struct Select<Forward<Ref>> { using Type = decltype(Ref); };
static_assert(__is_same(Select<Forward<value>>::Type, int&));
