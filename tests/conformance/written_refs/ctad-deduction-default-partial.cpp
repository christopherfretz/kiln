// Class template argument deduction in a function template's return type,
// where the implicit guide's default constant argument selects a partial
// specialization (`PS<T, void>`). The guide's deduction records no key of
// its own, so the default substituted in it belongs to the home that
// deduction runs in: the function's deduction key, whose place is the
// call (spec/ast.md §18.14.12, home derivation). Sibling of
// ctad-alias-default-partial.cpp (alias key).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: ctad-deduction-default-partial.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, void> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct CT { CT(T); static constexpr int value = V; };
template <class T> auto f(T t) -> IC<int, decltype(CT(t))::value + 0>;
static_assert(decltype(f(0))::value == 1);
