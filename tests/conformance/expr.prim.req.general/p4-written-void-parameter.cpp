// [dcl.fct]/4: a `void` parameter that is not the whole unnamed,
// unqualified list is ill-formed. kiln does not diagnose it in a
// requires-expression yet (WP-6313); the expression is false, as with
// clang 19 (WP-6276). clang 22 and GCC give an error.
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 22 diagnoses the parameters
template <class T> concept Named = requires(void v) { T(); };
template <class T> concept After = requires(int, void) { T(); };
template <class T> concept Before = requires(void, int) { T(); };
template <class T> concept Const = requires(const void) { T(); };
static_assert(!Named<int> && !After<int> && !Before<int> && !Const<int>);
