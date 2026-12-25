// [expr.prim.req.nested]/1, [expr.prim.req.compound]/1: a nested requirement
// whose operand holds a return-type-requirement: the parameter its
// type-constraint is checked with is none of the template around it, so the
// requirement is decided with the arguments. GCC 13 and 14 do not form the
// unused argument `void &` (WP-5771).
//@ expect: compile-ok
//@ std: c++20
struct X {};
template <class T> struct Bad { static_assert(sizeof(T) == 0, "instantiated"); };
template <class T, class U> concept Any = true;
template <class T> concept Ref = requires { requires requires { { 0 } -> Any<T &>; }; };
static_assert(Ref<int> && !Ref<void>);
template <class T> concept Skips = requires { requires requires { { 0 } -> Any<T &>; } && sizeof(Bad<T>) > 0; };
static_assert(!Skips<void>);
template <class T, bool B> struct Partial { static constexpr int value = 0; };
template <class T> struct Partial<T, requires { requires requires { { 0 } -> Any<T &>; }; }> {
  static constexpr int value = 1;
};
static_assert(Partial<void, false>::value == 1 && Partial<int, true>::value == 1);
template <class T> constexpr bool lambda() {
  return [](auto x) {
    return requires { requires requires { { 0 } -> Any<T &>; } && sizeof(Bad<T>) > sizeof(x); };
  }(1);
}
static_assert(!lambda<void>());
