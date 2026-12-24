// [temp.over.link]/5, [temp.inst]/2: a requires-expression that waits for
// its levels asks for a member or the size of a class nothing else in the
// unit completes. The requirement is behind one that is not known yet, so
// nothing completes the class, and the name of each function has the class
// (`mangle_vs_clang` compares the names).
//@ std: c++20
//@ expect: compile-ok
//@ requires: clang>=22
#include "Inputs/p5-requirement-copy-classes.h"
#define NAME(n, ...) \
  template <class T> int n(typename __VA_ARGS__<T> *) { return 1; } \
  int call_##n = n<Z>(static_cast<V<false> *>(nullptr));
NAME(member, X<S<int>>::template Member)
NAME(type, X<S<char>>::template Typedef)
NAME(size, X<S<bool>>::template Size)
NAME(nested, X<S<float>>::template Nested)
NAME(nested_size, X<S<double>>::template NestedSize)
NAME(enumerator, X<S<long>>::template Enumerator)
NAME(own_size, X<short>::template OwnSize)
NAME(own, X<short>::template Own)
NAME(inner_size, X<short>::template InnerSize)
NAME(inner, X<short>::template Inner)
NAME(object, X<short>::template Object)
NAME(type_size, X<S<unsigned>>::template TypedefSize)
NAME(align, X<Base<char16_t>>::template Align)
NAME(base, X<Base<char32_t>>::template Member)
NAME(type_type, W<P>::template Size)
NAME(type_member, W<P>::template Member)
// [dcl.ref]/6: `O &` and `O &&` with a reference `O`.
template <class A, class B> struct Pair { static constexpr bool v = true; };
template <class O> struct R {
  ALIAS(Left, requires Pair<O &, T>::v;);
  ALIAS(Right, requires Pair<O &&, T>::v;);
  ALIAS(Const, requires Pair<const O, T>::v;);
};
NAME(left_of_left, R<int &>::template Left)
NAME(left_of_right, R<int &&>::template Left)
NAME(left_of_const, R<const int>::template Left)
NAME(right_of_left, R<int &>::template Right)
NAME(right_of_right, R<int &&>::template Right)
NAME(right_of_const, R<const int>::template Right)
NAME(const_of_left, R<int &>::template Const)
NAME(const_of_right, R<int &&>::template Const)
NAME(const_of_const, R<volatile int>::template Const)
