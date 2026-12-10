// Sibling static proofs over class members and layout. Same `D6` as in
// fam-*.cpp; `Y(Meta *)` is noexcept and `Y(Other *)` is not. Both shapes
// are GAPs: `unaccounted=0` while the value flips between the -int and
// -long files.
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(long)); };
constexpr int V = 1; // the value clang 19 and 22 give
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T Val> struct IC { static constexpr T value = Val; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
struct D6 : TrB<long>::type {};
struct S { constexpr operator D6 *() const noexcept { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
struct Y { constexpr Y(Meta *) noexcept {} Y(Other *) {} };
// C1 GAP (exception_spec_is_proved): a member of a class template with a
// non-value-dependent noexcept-specifier.
template <class T> using NI = IC<bool, __is_nothrow_constructible(T)>;
template <class T> struct Z { Z() noexcept(noexcept(Y(S{}))); };
using c1 = NI<Z<int>>;
static_assert(c1::value == (V == 1));
// C2 GAP (type_has_fixed_layout): `sizeof` of a non-template class whose
// array bound is decided by a base query of `D6`.
struct K3 { char a[X(S{}).v]; };
template <class T> using SZ2 = IC<int, sizeof(K3) + 0 * sizeof(T)>;
using c2 = SZ2<int>;
static_assert(c2::value == V);
