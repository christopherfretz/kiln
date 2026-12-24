// [temp.constr.op]/2, /3: only the outer template is instantiated, so the first
// operand of the disjunction stays dependent and decides nothing yet. Nothing
// the second operand names is instantiated before the first is known, and then
// the first is satisfied. clang 22 and GCC 13, 14 and 16.1 agree (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 decides the disjunction while its first operand is dependent
template<class T> constexpr bool f() { return T::none; }
template<class T> constexpr bool generic_lambda() {
    return [](auto x) { return requires { requires sizeof(x) == sizeof(int) || f<T>(); }; }(1);
}
static_assert(generic_lambda<int>());
template<class T> struct Outer {
    template<class U, bool B = requires { requires sizeof(U) == sizeof(int) || f<T>(); }> struct Inner {};
};
Outer<int>::Inner<int> inner;
