// The warnings of the value of an alias argument obey a pragma around the
// deprecated names, at the definition and at the use, also under `-Werror`
// (WP-5845); inst-dependent-value-deprecated-clang19.cpp has them on.
//@ expect: compile-ok
//@ requires: clang<22
//@ std: c++17
//@ args: -Werror
//@ strict-diags
template <class...> using V = void;
struct A { int x; };
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
template <bool B, class T> struct [[deprecated("old")]] Old { using type = T; };
template <bool B, class T> using Ot = typename Old<B, T>::type;
template <bool B, class T> using At [[deprecated("alias")]] = typename Old<B, T>::type;
template <class T> Ot<sizeof(V<decltype(T::x)> *) != 0, long> cls(T *);
template <class T> At<sizeof(V<decltype(T::x)> *) != 0, long> alias(T *);
A a;
int n = sizeof(cls(&a)) + sizeof(alias(&a));
#pragma clang diagnostic pop
