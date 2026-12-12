// Twin of ctad-alias-default-partial.cpp without an alias: the same
// deduction, whose implicit guide's default constant argument selects a
// partial specialization, written at namespace scope and in a class
// template's member. The partial match is placed at the deduction's
// template name, in the member's instantiation for the latter.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: ctad-class-default-partial.refs
template <class T, class = void> struct PS { static constexpr int value = 2; };
template <class T> struct PS<T, void> { static constexpr int value = 1; };
template <class T, int V = PS<T>::value> struct CT { CT(T); static constexpr int value = V; };
static_assert(decltype(CT(0))::value == 1);
template <class T> struct W { static constexpr int value = decltype(CT(T()))::value; };
static_assert(W<long>::value == 1);
