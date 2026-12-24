// [temp.constr.normal]/1.4, [over.match.best.general]/2 at level 19: both
// the constructor of `G` and the deduction guide are constrained and an atom
// of the guide's constraint names the invalid argument, so ordering them is
// an error, as it is for two function templates. clang 19 prefers a declared
// guide to a constructor before it compares their constraints and accepts;
// clang 22 and GCC reject. A recorded deviation (docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-fail
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 does not compare the constraints of a guide and a constructor
//@ strict-diags
//@ diag: 18:46 error "no type named 'x' in 'Z'"
//@ diag: 21:43 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; };
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = sizeof(T *) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> concept Ok = sizeof(T) > 0;
template <class T> struct G { G(T, int) requires Ok<T>; };
template <class T> requires (Ok<T> && (Nx<Z, T> || V<T>)) G(T, int) -> G<T>;
using R = decltype(G{Y{}, 1});
