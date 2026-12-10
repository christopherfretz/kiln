// A key reads a variable template through its definition-time binding
// (no row). An initializer outside the pure forms, such as the
// is_base_of_v shape with __is_base_of, charges every key kind; a pure
// one (__is_integral) stays complete (WP-5018, WP-4629).
// [temp.res.general], [meta.rel].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: unproven-operand-var-template.refs

template <class T, T v> struct IC { static constexpr T value = v; };
template <class B, class D> constexpr bool base_of_v = __is_base_of(B, D);
template <class T> constexpr bool integral_v = __is_integral(T);
struct Base {};
struct Yes : Base {};
struct No {};
template <class T, bool B = base_of_v<Base, T>> struct D : IC<bool, B> {};
template <class T> using A = IC<bool, base_of_v<Base, T>>;
template <class T, IC<bool, base_of_v<Base, T>> V = {}> struct N {
  static constexpr bool value = V.value;
};
template <class T, bool B = integral_v<T>> struct DI : IC<bool, B> {};
template <class T> using AI = IC<bool, integral_v<T>>;
static_assert(D<Yes>::value && !D<No>::value);
static_assert(A<Yes>::value && !A<No>::value);
static_assert(N<Yes>::value && !N<No>::value);
static_assert(DI<int>::value && !DI<No>::value);
static_assert(AI<int>::value && !AI<No>::value);
