// [dcl.attr.deprecated]/2: at clang compat 19 the value of an alias argument
// is substituted where the template is defined, so a deprecated class or
// alias it names is reported there, once, also for a template that is never
// used, and once more at the use, as clang 19 does (WP-5845). A
// declaration that is deprecated itself gives no warning, and the deprecated
// member `type` is not reported at 19 by either compiler.
//@ expect: compile-ok
//@ requires: clang<22
//@ std: c++17
//@ strict-diags
//@ diag: 33:28 warning "'Old<true, long>' is deprecated: old"
//@ diag: 32:37 note "'Old<true, long>' has been explicitly marked deprecated here"
//@ diag: 40:20 warning "'At' is deprecated: alias"
//@ diag: 36:39 note "'At' has been explicitly marked deprecated here"
//@ diag: 33:28 warning "'Old<true, long>' is deprecated: old"
//@ diag: 32:37 note "'Old<true, long>' has been explicitly marked deprecated here"
//@ diag: 43:20 warning "'At' is deprecated: alias"
//@ diag: 36:39 note "'At' has been explicitly marked deprecated here"
//@ diag: 33:28 warning "'Old<true, long>' is deprecated: old"
//@ diag: 45:3 note "in instantiation of template type alias 'Ot' requested here"
//@ diag: 32:37 note "'Old<true, long>' has been explicitly marked deprecated here"
//@ diag: 33:28 warning "'Old<true, long>' is deprecated: old"
//@ diag: 32:37 note "'Old<true, long>' has been explicitly marked deprecated here"
//@ diag: 43:20 warning "'At' is deprecated: alias"
//@ diag: 36:39 note "'At' has been explicitly marked deprecated here"
//@ diag: 33:28 warning "'Old<true, long>' is deprecated: old"
//@ diag: 45:3 note "in instantiation of template type alias 'Ot' requested here"
//@ diag: 49:59 note "in instantiation of function template specialization 'body<A>' requested here"
//@ diag: 32:37 note "'Old<true, long>' has been explicitly marked deprecated here"
template <class...> using V = void;
struct A { int x; };
template <bool B, class T> struct [[deprecated("old")]] Old { using type = T; };
template <bool B, class T> using Ot = typename Old<B, T>::type;
template <bool B, class T> struct Ok { using type [[deprecated("mem")]] = T; };
template <bool B, class T> using Mt = typename Ok<B, T>::type;
template <bool B, class T> using At [[deprecated("alias")]] = typename Ok<B, T>::type;

template <class T> Ot<sizeof(V<decltype(T::x)> *) != 0, long> unused_class(T *);
template <class T> Mt<sizeof(V<decltype(T::x)> *) != 0, long> unused_member(T *);
template <class T> At<sizeof(V<decltype(T::x)> *) != 0, long> unused_alias(T *);
template <class T> [[deprecated("fn")]] Ot<sizeof(V<decltype(T::x)> *) != 0, long> in_deprecated(T *);
template <class T> Ot<sizeof(V<decltype(T::x)> *) != 0, long> used_class(T *);
template <class T> At<sizeof(V<decltype(T::x)> *) != 0, long> used_alias(T *);
template <class T> long body() {
  Ot<sizeof(V<decltype(T::x)> *) != 0, long> v = 1;
  return v;
}
A a;
int n = sizeof(used_class(&a)) + sizeof(used_alias(&a)) + body<A>();
