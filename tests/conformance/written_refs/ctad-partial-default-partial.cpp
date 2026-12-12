// Class template argument deduction in a partial specialization's
// template argument, where the implicit guide's default constant argument
// selects another partial specialization (`PS<T, void>`). The guide's
// deduction records no key of its own, so the default substituted in it
// belongs to the home that deduction runs in: the partial-match key of
// `Q<int, void>`, which the inner match's place names (spec/ast.md
// §18.14.12, home derivation). Sibling of ctad-alias-default-partial.cpp
// (alias key).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: ctad-partial-default-partial.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, void> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct CT { CT(T); static constexpr int value = V; };
template <class T, class = void> struct Q { static constexpr int value = 0; };
template <class T> struct Q<T, decltype(void(CT(T())))> { static constexpr int value = 1; };
static_assert(Q<int>::value == 1);
