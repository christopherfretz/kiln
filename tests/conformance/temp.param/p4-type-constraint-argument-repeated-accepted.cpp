// [dcl.spec.auto]/1, [temp.param]/4: each placeholder is checked with the
// arguments it is written with: the line of __builtin_LINE() is that of
// this placeholder, and not of an earlier one with equal arguments, here in
// a template that is not instantiated. The type-constraint is satisfied
// from the line `first` on (WP-6030).
//@ expect: compile-ok
//@ std: c++20
constexpr int first = 14;
template <class T, int N> concept Since = N >= first;

template <class Z> Since<__builtin_LINE()> auto unused(Z z) { return z; }

// Line 14.
Since<__builtin_LINE()> auto variable = 1;
Since<__builtin_LINE()> auto function() { return 2; }
auto trailing() -> Since<__builtin_LINE()> auto { return 3; }
auto *allocated = new Since<__builtin_LINE()> auto(4);
template <class Z> Since<__builtin_LINE()> auto in_template(Z z) { return z; }
template <class Z> auto in_template2(Z z) -> Since<__builtin_LINE()> auto { return z; }
template <class Z> Since<__builtin_LINE()> auto variable_template = Z(1);
static_assert(sizeof(in_template(5)) == sizeof(int));
static_assert(sizeof(in_template2(5)) == sizeof(int));
static_assert(sizeof(variable_template<int>) == sizeof(int));
