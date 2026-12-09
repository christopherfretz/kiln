// [dcl.fct.def.default]/5, [class.dtor]: an out-of-line defaulted destructor
// of a class template is user-provided both before and after its definition
// is instantiated, so `__is_trivially_destructible` stays false regardless of
// instantiation order (WP-4977).
//@ expect: compile-ok
//@ std: c++20

template <class T> struct D {
  ~D();
};
template <class T> D<T>::~D() = default;

static_assert(!__is_trivially_destructible(D<int>));
void f() { D<int> d; }
static_assert(!__is_trivially_destructible(D<int>));
