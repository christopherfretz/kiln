// [over.match.viable]/3: forms of lambda-clause-in-constraint.cpp that clang
// gets wrong. Clang 22 rejects the abbreviated function template ("non-templated
// function cannot have a requires clause").
//@ std: c++20
//@ oracle: gcc
//@ skip(clang): clang 22 rejects the abbreviated function template
struct S { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
struct Yes { char x[4]; };
struct No { char x[9]; };

Yes abbreviated(auto q) requires ([](decltype(q)) requires (decltype(q)::v) { return 1; }({}) == 1);
No abbreviated(...);
static_assert(sizeof(abbreviated(S{})) == 4);
static_assert(sizeof(abbreviated(N{})) == 9);

int main() {}
