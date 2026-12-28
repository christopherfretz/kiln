// [temp.res.general]/6: no valid specialization can be made of `Unused`,
// so no diagnostic is required. kiln gives none at either clang compat
// level, as GCC 14; clang 19 and 22 report the missing `type`, although the
// template is never used. The same argument is a substitution failure when
// the template is used (WP-5845).
//@ expect: compile-ok
//@ skip(clang): clang reports the missing member of a template never used
//@ std: c++17
template <class...> using V = void;
template <bool, class T> struct E {};
template <class T> struct E<false, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
template <class T, class U = Et<sizeof(V<decltype(T::x)> *) != 0, long>> struct Unused;
struct A { int x; };
template <class T, class U = Et<sizeof(V<decltype(T::x)> *) != 0, long>> char f(T);
template <class T> int f(...);
static_assert(sizeof(f<A>(A{})) == sizeof(int));
Et<false, long> v = 1;
static_assert(sizeof(v) == sizeof(long));
