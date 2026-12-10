// Sibling static proofs over the non-dependent parts of a template's
// definition (including an alias template's own), and non-template
// constexpr bodies. `D6`'s base is chosen by
// `noexcept(W<long>())` inside `TrB<long>`'s member typedef, so `D6` is in
// `extent_miss`; `X(S{})` picks `X(Meta *)` or `X(Other *)` by a base query
// of `D6`. Every shape below is a GAP: `unaccounted=0` while the value
// flips between the -int and -long files.
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(long)); };
constexpr int V = 1; // the value clang 19 and 22 give every shape
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T Val> struct IC { static constexpr T value = Val; };
struct Meta {};
struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
struct D6 : TrB<long>::type {};
struct S { constexpr operator D6 *() const { return nullptr; } };
struct X { int v; constexpr X(Meta *) : v(1) {} constexpr X(Other *) : v(2) {} };
// F1 GAP (function_body_is_proved): a function template's body.
template <class T> constexpr int f1() { return X(S{}).v; }
template <class T> using A1 = IC<int, f1<T>()>;
using a1 = A1<int>;
static_assert(a1::value == V);
// F2 GAP (default_arg_is_proved): a function template's default argument.
template <class T> constexpr int f2(T, int x = X(S{}).v) { return x; }
template <class T> using A2 = IC<int, f2(T{})>;
using a2 = A2<int>;
static_assert(a2::value == V);
// F3 GAP (field_nsdmi_is_proved): a class template's default member
// initializer.
template <class T> struct Q3 { int m = X(S{}).v; };
template <class T> using A3 = IC<int, Q3<T>{}.m>;
using a3 = A3<int>;
static_assert(a3::value == V);
// F5 GAP (enum_part_is_proved): an enumerator of a class template.
template <class T> struct E5 { enum { v = X(S{}).v }; };
template <class T> using A5 = IC<int, E5<T>::v>;
using a5 = A5<int>;
static_assert(a5::value == V);
// F9 GAP (non-template constexpr body): a variable template whose
// initializer calls a non-template constexpr function.
constexpr int fx() { return X(S{}).v; }
template <class T> constexpr T v9 = fx();
template <class T> using A9 = IC<T, v9<T>>;
using a9 = A9<int>;
static_assert(a9::value == V);
// F10 GAP (non-template constexpr body): a non-template constructor's
// mem-initializer.
struct X2 { int v; constexpr X2(int) : v(X(S{}).v) {} };
template <class T> constexpr T v10 = X2(0).v;
template <class T> using A10 = IC<T, v10<T>>;
using a10 = A10<int>;
static_assert(a10::value == V);
// F11 GAP (non-template constexpr body): the function called directly.
template <class T> using A11 = IC<int, fx() + 0 * sizeof(T)>;
using a11 = A11<int>;
static_assert(a11::value == V);
// F12 GAP (alias template definition): a non-dependent part of an alias
// template's own definition, evaluated once where the template is written.
template <class T> using A12 = IC<int, X(S{}).v + 0 * sizeof(T)>;
using a12 = A12<int>;
static_assert(a12::value == V);
