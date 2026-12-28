// [temp.type]/1: two written forms of an argument with one value name one
// type, so these are redeclarations, as clang 19 and 22 have it (kiln at
// clang compat 22 does not yet, WP-5863). GCC 14 compares the expressions
// and rejects them (WP-5845).
//@ expect: compile-ok
//@ requires: clang<22
//@ std: c++17
template <class...> using V = void;
template <bool, class T> struct E {};
template <class T> struct E<true, T> { using type = T; };
template <bool B, class T> using Et = typename E<B, T>::type;
struct A { int x; };

template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, T *> f(T *);
template <class T> Et<true, T *> f(T *) { return 0; }

template <class T> Et<true, T *> g(T *);
template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, T *> g(T *) { return 0; }

template <class T> Et<sizeof(V<decltype(T::x)> *) != 0, T *> h(T *);
template <class T> Et<sizeof(V<decltype(T::x)> *) == sizeof(void *), T *> h(T *) { return 0; }

template <class T> struct S { Et<sizeof(V<decltype(T::x)> *) != 0, long> g(); };
template <class T> long S<T>::g() { return 0; }

A a;
auto *p = f(&a);
auto *q = g(&a);
auto *r = h(&a);
static_assert(sizeof(S<A>().g()) == sizeof(long));
