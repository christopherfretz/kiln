// [over.over]/5 (CWG2918) at level 19: of two satisfied non-template
// functions the more constrained is chosen, as at level 22. clang 19 finds
// the address ambiguous. The same holds when an argument in the constraint's
// parameter mapping is invalid (`B`): ill-formed, but level 19 does not form
// a normal form against an unconstrained function. A recorded deviation (docs/status/deviations.md);
// clang 22: cwg2918-constraints.cpp.
//@ std: c++20
//@ expect: compile-ok
//@ args: -fclang-compat=19
//@ skip(clang): clang 19 finds the address ambiguous
template <class T> concept V = T::v;
struct Y { static constexpr bool v = true; };
struct N { static constexpr bool v = false; };
template <class T> struct M {
  static int q(int); static int q(int) requires V<T>;
  int h(int); int h(int) requires V<T>;
};
int (*static_member)(int) = M<Y>::q;
int (M<Y>::*to_member)(int) = &M<Y>::h;
int (*unsatisfied)(int) = M<N>::q;
template <class T> auto p(int) -> decltype(static_cast<int (*)(int)>(M<T>::q), 1) { return 1; }
template <class T> char p(long);
static_assert(sizeof(p<Y>(0)) == sizeof(int));
struct Z {};
template <class T> concept Any = sizeof(T *) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> struct B { static int q(int); static int q(int) requires (Nx<Z, T> || V<T>); };
template <class T> auto b(int) -> decltype(static_cast<int (*)(int)>(B<T>::q), 1) { return 1; }
template <class T> char b(long);
static_assert(sizeof(b<Y>(0)) == sizeof(int));
