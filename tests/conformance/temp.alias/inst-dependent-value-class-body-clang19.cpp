// The alias argument's value is substituted where the template is defined,
// which defines `H<true, long>`; an error in its body is reported although
// `f` is never used. clang 19 and 22 do the same; GCC 14 and kiln at clang
// compat 22 accept (inst-dependent-value-class-body.cpp; WP-5845).
//@ expect: compile-fail
//@ requires: clang<22
//@ std: c++17
//@ diag: 13:17 error "static assertion failed due to requirement '!true': body"
//@ diag: 16:28 note "in instantiation of template class 'H<true, long>' requested here"
//@ diag: 17:20 note "in instantiation of template type alias 'Ht' requested here"
template <class...> using V = void;
template <bool B, class T> struct H {
  static_assert(!B, "body");
  using type = T;
};
template <bool B, class T> using Ht = typename H<B, T>::type;
template <class T> Ht<sizeof(V<decltype(T::x)> *) != 0, long> f(T *);
