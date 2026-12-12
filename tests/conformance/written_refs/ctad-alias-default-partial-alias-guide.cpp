// Alias template argument deduction (an alias's deduction guide) inside
// another alias template, where the alias's default constant argument
// selects a partial specialization (`PS<T, void>`). The guide's deduction
// records no key of its own, so the default substituted in it belongs to
// the home that deduction runs in: the enclosing alias key, which the
// partial match's place names (spec/ast.md §18.14.12, home derivation).
// Sibling of ctad-alias-default-partial.cpp (constructor guide).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: ctad-alias-default-partial-alias-guide.refs
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, void> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct CT { CT(T); static constexpr int value = V; };
template <class T, int V = PS<T>::value> using CA = CT<T, V>;
template <class T> using A = IC<int, decltype(CA(T()))::value + 0>;
static_assert(A<int>::value == 1);
