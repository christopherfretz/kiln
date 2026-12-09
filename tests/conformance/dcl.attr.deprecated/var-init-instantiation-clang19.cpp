// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): at clang compat 19,
// deduction substitution of a trailing return type inside a `[[deprecated]]`
// variable's initializer (namespace-scope or block-scope) emits deprecation
// warnings without the deduced-argument note (var-init-instantiation-clang22.cpp
// covers clang 22), while `typename T::X` in a class template member typedef
// reached through a TU alias template does not warn at compat 19.
//@ std: c++23
//@ requires: clang<22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 22:45 warning "'old' is deprecated: old"
//@ diag: 17:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 22:45 warning "'old' is deprecated: old"
//@ diag: 17:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 35:9 warning "'k' is deprecated: dl"
//@ diag: 34:5 note "'k' has been explicitly marked deprecated here"
[[deprecated("old")]] int old(int);
struct Holder {
  using X [[deprecated("dx")]] = int;
};

template <class T> auto sf(T t) -> decltype(old(t)) { return 0; }
template <class T> struct TWrapDep {
  using type = typename T::X;
};
template <class T> using AliasTWrapDep = typename TWrapDep<T>::type;
template <class T> using PlainX = typename T::X;

[[deprecated("dv")]] int c = sizeof(sf(1));
[[deprecated("dv")]] int c2 = sizeof(AliasTWrapDep<Holder>);
[[deprecated("dv")]] int e = sizeof(PlainX<Holder>);

void fn() {
  [[deprecated("dl")]] int k = sizeof(sf(1.0));
  (void)k;
}
