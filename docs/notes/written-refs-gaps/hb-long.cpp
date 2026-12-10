// The subobject walk (`operand_walk`) reads only `extent_miss`. `H<long>`'s
// base comes from `noexcept(W<long>())` in its base clause, which a
// base-clause key accounts (`base-clause:H<long> unaccounted=1`) instead of
// `H<long>`'s extent, so neither `H<long>` nor `D6` enters `extent_miss`, and
// a reader whose value depends on `D6`'s base stays complete. Both shapes
// are GAPs: `unaccounted=0` while the value flips between the -int and
// -long files. (With a field `Dt<noexcept(W<T>())> d;` in `H`, `H<long>`
// misses through its extent and both charge.)
template <class T, T Val> struct IC { static constexpr T value = Val; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(long)); };
constexpr int V = 1; // the value clang 19 and 22 give
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {};
struct Other {};
template <class T> struct H : Pick<noexcept(W<T>()), Meta, Other>::type {};
struct D6 : H<long> {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
// H1 GAP: a variable template's initializer (its read set walks `D6`).
template <class T> constexpr T v1 = X(S{}).v;
template <class T> using A1 = IC<T, v1<T>>;
using h1 = A1<int>;
static_assert(h1::value == V);
// H2 GAP: a trait (its read set walks `D6`).
template <class T> using T7 = IC<bool, __is_convertible(D6 *, T)>;
using h2 = T7<Meta *>;
static_assert(h2::value == (V == 1));
