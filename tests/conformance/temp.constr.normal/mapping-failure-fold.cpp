// [temp.constr.normal]/1.4 (P2963, C++26): a fold over concepts whose
// element has an invalid argument is not satisfied. It is no substitution
// failure of an enclosing template, so `p(int)` stays a candidate; the
// answer is the same each time and in every kind of unit (see the -pch and -module tests).
//@ expect: compile-ok
//@ std: c++26
struct Y { static constexpr bool v = true; };
struct Y2 : Y {};
struct Z {};
template <class T> concept V = T::v;
template <class T> concept Any = true;
template <class T> concept Ok = sizeof(T) > 0;
template <class... T> concept All = (Any<typename T::x> && ...);
template <class T> requires Ok<T> int q(T, int);
template <class T> requires (Ok<T> && (All<Z, Z> || V<T>)) int q(T, int);
template <class W> constexpr auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template <class W> constexpr int p(long) { return 2; }
inline constexpr int first = p<Y>(0) * 10 + p<Y>(0);
static_assert(first == 11);
static_assert(p<Y>(0) * 10 + p<Y>(0) == 11);
static_assert(p<Y2>(0) * 10 + p<Y2>(0) == 11);
