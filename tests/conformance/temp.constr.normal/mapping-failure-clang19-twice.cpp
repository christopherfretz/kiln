// [temp.constr.normal]/1.4 at level 19: a parameter mapping with an invalid
// type that no atom names is no substitution failure of an enclosing
// template, so `p(int)` stays a candidate; the answer is the same each time
// and in every kind of unit (see the -pch and -module tests). clang 22 rejects.
//@ expect: compile-ok
//@ std: c++20
//@ requires: clang<22
struct Y { static constexpr bool v = true; };
struct Y2 : Y {};
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
template <class A, class T> concept Nx = Any<typename A::x>;
template <class T> int q(T, int);
template <class T> requires (Nx<Z, T> || V<T>) int q(T, int);
template <class W> constexpr auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template <class W> constexpr int p(long) { return 2; }
inline constexpr int first = p<Y>(0) * 10 + p<Y>(0);
static_assert(first == 11);
static_assert(p<Y>(0) * 10 + p<Y>(0) == 11);
static_assert(p<Y2>(0) * 10 + p<Y2>(0) == 11);
