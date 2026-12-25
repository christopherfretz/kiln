// [except.spec]/13: the place of the first use never changes the answer of
// a nothrow trait: after a use outside, before one, in a concept, in a
// requires-clause, in a generic lambda, and in a member template of a class
// template (WP-5832).
//@ std: c++20
//@ expect: run
struct X { X() noexcept; X(const X &) noexcept; X &operator=(const X &) noexcept; };
struct Y { Y(); Y(const Y &); Y &operator=(const Y &); };

namespace before {
struct Z { X x; };
struct T { Y y; };
constexpr bool z = noexcept(Z()), t = noexcept(T());
template <class Q> constexpr bool vz = __is_nothrow_constructible(Z);
template <class Q> constexpr bool vt = __is_nothrow_constructible(T);
static_assert(z && vz<int> && !t && !vt<int>);
}
namespace after {
struct Z { X x; };
struct T { Y y; };
template <class Q> constexpr bool vz = __is_nothrow_constructible(Z);
template <class Q> constexpr bool vt = __is_nothrow_constructible(T);
constexpr bool z = noexcept(Z()), t = noexcept(T());
static_assert(z && vz<int> && !t && !vt<int>);
}
namespace concepts {
struct Z { X x; };
struct T { Y y; };
template <class Q> concept CZ = __is_nothrow_constructible(Z);
template <class Q> concept CT = __is_nothrow_constructible(T);
static_assert(CZ<int> && !CT<int>);
}
namespace clauses {
struct Z { X x; };
struct T { Y y; };
template <class Q> requires(__is_nothrow_assignable(Z &, const Z &)) constexpr int f(Q) { return 1; }
constexpr int f(...) { return 2; }
template <class Q> requires(__is_nothrow_assignable(T &, const T &)) constexpr int g(Q) { return 1; }
constexpr int g(...) { return 2; }
static_assert(f(0) == 1 && g(0) == 2);
}
namespace lambdas {
struct Z { X x; };
struct T { Y y; };
constexpr auto lz = [](auto) { return __is_nothrow_constructible(Z, const Z &); };
constexpr auto lt = [](auto) { return __is_nothrow_constructible(T, const T &); };
static_assert(lz(0) && !lt(0));
}
namespace member_templates {
struct Z { X x; };
struct T { Y y; };
template <class Q> struct A {
  template <class R> static constexpr int f() {
    return (__is_nothrow_constructible(Z) ? 1 : 2) + (__is_nothrow_constructible(T) ? 10 : 20);
  }
};
static_assert(A<int>::f<int>() == 21);
}
namespace arguments {
struct Z { X x; };
struct T { Y y; };
template <bool B> struct C { static constexpr int v = B ? 1 : 2; };
template <class Q, int N = C<__is_nothrow_constructible(Z)>::v,
          int M = C<__is_nothrow_constructible(T)>::v>
constexpr int f(Q) { return N * 10 + M; }
static_assert(f(0) == 12);
}
namespace conversions {
struct Z { X x; };
struct T { Y y; };
template <class Q> constexpr bool vz = __is_nothrow_convertible(const Z &, Z);
template <class Q> constexpr bool vt = __is_nothrow_convertible(const T &, T);
static_assert(vz<int> && !vt<int>);
}
int main() {}
