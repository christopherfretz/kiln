// [dcl.type.class.deduct]/1, [temp.inst]/7, [temp.mem] (WP-3861): a
// static data member template of a class template whose declared type is
// a placeholder for a deduced class type is deduced, from its initializer
// instantiated with both levels of arguments, when the specialization is
// named. GCC 16.1 agrees.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 leave the specialization's type undeduced (`const H2`); clang 22 then reports that its type depends on itself
template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};
template <class U> struct O {
  template <class T> static constexpr H2 m = T{} + U{};
};
static_assert(__is_same(decltype(O<long>::m<int>), const H2<long>));
static_assert(O<long>::m<int>.t == 0);
