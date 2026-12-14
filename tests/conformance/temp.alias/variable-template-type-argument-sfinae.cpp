// [temp.alias]/3, [temp.deduct.general]/8 (WP-5245). Selecting value<void>
// leaves the written argument for substitution into the function parameter.
// Missing T::member is a deduction failure in the immediate context.
//@ std: c++20

template <class...> using void_t = void;
template <class> constexpr bool value = false;
template <bool> struct Select {};

template <class T>
constexpr int f(T, Select<value<void_t<typename T::member>>>* = nullptr) {
  return 1;
}
constexpr int f(...) { return 2; }

struct HasType { using member = int; };
struct NoType {};
static_assert(f(HasType{}) == 1);
static_assert(f(NoType{}) == 2);
