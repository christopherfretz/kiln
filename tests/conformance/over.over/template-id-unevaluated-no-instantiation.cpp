// [over.over]/1, /3, [basic.def.odr]/3, /7, [temp.inst]/5,
// [expr.context]/1: real unevaluated operands (`sizeof`, `decltype`,
// `noexcept`, `typeid`, `requires`) naming an early-resolved function
// template-id must not odr-use or instantiate its specialization, either
// at top level or inside a template instantiation.
//@ std: c++20
//@ expect: compile-ok
namespace std { class type_info; }

template<class T> int bad(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
template<class T> constexpr int bad_ce(T) {
  static_assert(sizeof(T) == 0);
  return 1;
}
struct S { int (*p)(int); };

constexpr unsigned long sz1 = sizeof(&bad<int>);
constexpr unsigned long sz2 = sizeof(&bad_ce<int>);
constexpr unsigned long sz3 = sizeof(S(&bad<int>));
using ty1 = decltype(&bad<int>);
using ty2 = decltype(&bad_ce<int>);
constexpr bool nx1 = noexcept(&bad<int>);
constexpr bool nx2 = noexcept(&bad_ce<int>);
constexpr bool rq1 = requires { &bad<int>; &bad_ce<int>; S(&bad<int>); };
const std::type_info& ti1 = typeid(&bad<int>);
const std::type_info& ti2 = typeid(&bad_ce<int>);

template<class T> constexpr unsigned long use_uneval() {
  using dt1 = decltype(&bad<int>);
  using dt2 = decltype(&bad<T>);
  (void)sizeof(dt1);
  (void)sizeof(dt2);
  (void)noexcept(&bad<int>);
  (void)noexcept(&bad_ce<T>);
  (void)typeid(&bad<int>);
  (void)typeid(&bad_ce<T>);
  return sizeof(&bad<int>) + sizeof(&bad_ce<T>) + sizeof(S(&bad<T>));
}

constexpr unsigned long sz4 = use_uneval<int>();
static_assert(sz1 > 0 && sz2 > 0 && sz3 > 0 && sz4 > 0 && nx1 && nx2 && rq1);
