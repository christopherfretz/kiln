// Class template argument deduction through an inherited constructor
// (C++23) inside an alias template, where the inherited guide's default
// constant argument selects a partial specialization (`PS<T, void>`). The
// guide's deduction records no key of its own, so the default substituted
// in it belongs to the home that deduction runs in: the alias key, which
// the partial match's place names (spec/ast.md §18.14.12, home derivation).
// Sibling of ctad-alias-default-partial.cpp (constructor guide).
//@ std: c++23
//@ args: -fkiln-written-ref-keys
//@ written-refs: ctad-alias-default-partial-inherited.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, void> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct B { B(T); static constexpr int value = V; };
template <class T, int V = PS<T>::value> struct D : B<T, V> { using B<T, V>::B; };
template <class T> using A = IC<int, decltype(D(T()))::value + 0>;
static_assert(A<int>::value == 1);
