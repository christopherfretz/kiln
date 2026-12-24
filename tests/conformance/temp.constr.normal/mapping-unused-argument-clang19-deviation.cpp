// [temp.constr.normal]/1.4, [temp.constr.atomic]/1 at level 19: no atomic
// constraint of `In` names its parameter `U`, so the invalid argument
// `T::x` is in no parameter mapping and the constraint is satisfied, as at
// level 22. clang 19 takes it as not satisfied and selects the other
// overload. A recorded deviation (docs/status/deviations.md).
//@ std: c++20
//@ expect: compile-ok
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 fails the concept-id for an argument that no atom names
struct Z {};
template <class T, class U> concept In = sizeof(T) > 0;
template <class T> concept L0 = In<T, typename T::x>;
static_assert(L0<Z>);
template <class T> requires L0<T> int f(T);
template <class T> char f(T);
static_assert(sizeof(f(Z{})) == sizeof(int));
