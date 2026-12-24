// The deprecated class that the value of an alias argument names is an error
// under `-Werror` at the definition of a template that is never used, as
// clang 19 has it (WP-5845).
//@ expect: compile-fail
//@ requires: clang<22
//@ std: c++17
//@ args: -Werror
//@ strict-diags
//@ diag: 13:28 error "'Old<true, long>' is deprecated: old"
//@ diag: 12:37 note "'Old<true, long>' has been explicitly marked deprecated here"
template <class...> using V = void;
template <bool B, class T> struct [[deprecated("old")]] Old { using type = T; };
template <bool B, class T> using Ot = typename Old<B, T>::type;
template <class T> Ot<sizeof(V<decltype(T::x)> *) != 0, long> f(T *);
