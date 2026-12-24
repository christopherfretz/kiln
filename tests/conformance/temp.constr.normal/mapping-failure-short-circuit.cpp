// [temp.constr.normal]/1.4, [temp.constr.op]/2-3: the left operand decides,
// so satisfaction never reaches the concept-id whose argument is invalid.
// The program is ill-formed, no diagnostic required, and kiln accepts at
// every level: it forms the normal form only for a comparison or when a check
// met the invalid argument. clang 22 substitutes every argument first and
// GCC the disjunction's too; both reject. clang 19 accepts. A recorded
// deviation (docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): clang 22 substitutes every concept argument when it checks constraints
struct Y { static constexpr bool v = true; };
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = sizeof(T *) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> requires (V<T> || Nx<Z, T>) int either(T);
using R = decltype(either(Y{}));
template <class T> long both(T);
template <class T> requires (!V<T> && Nx<Z, T>) int both(T, int = 0);
static_assert(sizeof(both(Y{})) == sizeof(long));
