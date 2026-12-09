// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): at clang compat 22,
// deduction substitution of a trailing return type (with its deduced-argument
// note) and `typename T::X` in a class template member typedef reached through
// a TU alias template both warn inside a `[[deprecated]]` variable's
// initializer (namespace-scope or block-scope), while a direct TU alias
// `typename T::X` stays suppressed.
//@ std: c++23
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 39:45 warning "'old' is deprecated: old"
//@ diag: 46:37 note "while substituting deduced template arguments into function template 'sf' [with T = int]"
//@ diag: 31:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 41:28 warning "'X' is deprecated: dx"
//@ diag: 43:20 note "in instantiation of template class 'TWrapDep<Holder>' requested here"
//@ diag: 47:38 note "in instantiation of template type alias 'AliasTWrapDep' requested here"
//@ diag: 33:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 39:45 warning "'old' is deprecated: old"
//@ diag: 51:39 note "while substituting deduced template arguments into function template 'sf' [with T = double]"
//@ diag: 31:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 41:28 warning "'X' is deprecated: dx2"
//@ diag: 43:20 note "in instantiation of template class 'TWrapDep<Holder2>' requested here"
//@ diag: 52:40 note "in instantiation of template type alias 'AliasTWrapDep' requested here"
//@ diag: 36:13 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:9 warning "'k' is deprecated: dl"
//@ diag: 51:5 note "'k' has been explicitly marked deprecated here"
//@ diag: 55:9 warning "'k2' is deprecated: dl"
//@ diag: 52:5 note "'k2' has been explicitly marked deprecated here"
//@ diag: 56:9 warning "'k3' is deprecated: dl"
//@ diag: 53:5 note "'k3' has been explicitly marked deprecated here"
[[deprecated("old")]] int old(int);
struct Holder {
  using X [[deprecated("dx")]] = int;
};
struct Holder2 {
  using X [[deprecated("dx2")]] = int;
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
  [[deprecated("dl")]] int k2 = sizeof(AliasTWrapDep<Holder2>);
  [[deprecated("dl")]] int k3 = sizeof(PlainX<Holder2>);
  (void)k;
  (void)k2;
  (void)k3;
}
