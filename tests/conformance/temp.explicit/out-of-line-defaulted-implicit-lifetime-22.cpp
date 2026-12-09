// [dcl.fct.def.default]/5, [class.prop]: an out-of-line defaulted destructor
// of a class template is user-provided both before and after its definition
// is instantiated, so `__builtin_is_implicit_lifetime` stays false regardless
// of instantiation order (WP-4977).
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang>=22

template <class T> struct D {
  ~D();
};
template <class T> D<T>::~D() = default;

static_assert(!__builtin_is_implicit_lifetime(D<int>));
void f() { D<int> d; }
static_assert(!__builtin_is_implicit_lifetime(D<int>));
