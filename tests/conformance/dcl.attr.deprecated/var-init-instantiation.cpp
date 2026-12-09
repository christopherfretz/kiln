// [dcl.attr.deprecated]/4, [temp.alias] (WP-4861): non-alias template
// instantiations running inside a `[[deprecated]]` variable's initializer
// (namespace-scope or block-scope) do not inherit the variable's
// `[[deprecated]]` suppression: class template static data members, `constexpr`
// function template bodies, and class template member typedefs reached through
// a translation-unit alias template all emit deprecation warnings, while direct
// non-instantiated uses and pure file-scope alias-template substitutions stay
// suppressed.
//@ std: c++23
//@ expect: compile-ok
//@ strict-diags
//@ diag: 45:35 warning "'old' is deprecated: old"
//@ diag: 54:38 note "in instantiation of static data member 'S<int>::v' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 47:58 warning "'old' is deprecated: old"
//@ diag: 55:30 note "in instantiation of function template specialization 'cf<int>' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 49:25 warning "'old' is deprecated: old"
//@ diag: 51:20 note "in instantiation of template class 'TWrap<int>' requested here"
//@ diag: 56:37 note "in instantiation of template type alias 'AliasTWrap' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 45:35 warning "'old' is deprecated: old"
//@ diag: 63:48 note "in instantiation of static data member 'S<signed char>::v' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 47:58 warning "'old' is deprecated: old"
//@ diag: 64:33 note "in instantiation of function template specialization 'cf<double>' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 49:25 warning "'old' is deprecated: old"
//@ diag: 51:20 note "in instantiation of template class 'TWrap<long>' requested here"
//@ diag: 65:40 note "in instantiation of template type alias 'AliasTWrap' requested here"
//@ diag: 42:3 note "'old' has been explicitly marked deprecated here"
//@ diag: 68:9 warning "'k' is deprecated: dl"
//@ diag: 63:5 note "'k' has been explicitly marked deprecated here"
//@ diag: 69:9 warning "'k2' is deprecated: dl"
//@ diag: 64:5 note "'k2' has been explicitly marked deprecated here"
//@ diag: 70:9 warning "'k3' is deprecated: dl"
//@ diag: 65:5 note "'k3' has been explicitly marked deprecated here"
//@ diag: 71:9 warning "'k4' is deprecated: dl"
//@ diag: 66:5 note "'k4' has been explicitly marked deprecated here"
//@ diag: 72:9 warning "'k5' is deprecated: dl"
//@ diag: 67:5 note "'k5' has been explicitly marked deprecated here"
[[deprecated("old")]] int old(int);

template <class T> struct S {
  static constexpr int v = sizeof(old(T()));
};
template <class T> constexpr int cf(T t) { return sizeof(old(t)); }
template <class T> struct TWrap {
  using type = decltype(old(T()));
};
template <class T> using AliasTWrap = typename TWrap<T>::type;
template <class T> using PlainA = decltype(old(T()));

[[deprecated("dv")]] int a = S<int>::v;
[[deprecated("dv")]] int b = cf(1);
[[deprecated("dv")]] int c = sizeof(AliasTWrap<int>);

// Negative controls: still suppressed.
[[deprecated("dv")]] int d = sizeof(old(1));
[[deprecated("dv")]] int e = sizeof(PlainA<int>);

void fn() {
  [[deprecated("dl")]] int k = S<signed char>::v;
  [[deprecated("dl")]] int k2 = cf(1.0);
  [[deprecated("dl")]] int k3 = sizeof(AliasTWrap<long>);
  [[deprecated("dl")]] int k4 = sizeof(old(1));
  [[deprecated("dl")]] int k5 = sizeof(PlainA<long>);
  (void)k;
  (void)k2;
  (void)k3;
  (void)k4;
  (void)k5;
}
