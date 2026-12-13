// [dcl.fct.def.default]/5, [class.dtor]: an out-of-line defaulted destructor
// of a class template is user-provided both before and after its definition
// is instantiated, so `__is_trivially_destructible` stays false regardless of
// instantiation order (WP-4977).
//@ expect: compile-ok
//@ std: c++20

template <class T> struct D {
  int x;
  constexpr ~D();
};
template <class T> constexpr D<T>::~D() = default;

static_assert(!__is_trivially_destructible(D<int>));
constexpr int f() {
  D<int> d{1};
  return d.x;
}
static_assert(f() == 1);
static_assert(!__is_trivially_destructible(D<int>));
