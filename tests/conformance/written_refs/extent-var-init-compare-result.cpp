// The operator that a defaulted comparison of built-in members applies to the
// result of `<=>` (WP-5824, spec/ast.md §18.14.11): a defaulted `<` evaluates
// `(x <=> y) < 0`, and a defaulted `<=>` tests each member with `!= 0`.
// Overload resolution can choose a program's operator there, whose body then
// counts, so the class charges for an operator found at the `= default` that
// could take a comparison category and `0`. `std`'s own operators, as in the
// libraries, take `0` by a user's conversion. When a program's operator does
// so too, only `!=` can win, over the rewritten `==`.
// Section 1: `cert=0` in both versions (`1` and `2`) of each program, with
// and without a use above. They differ in an explicit specialization no row
// or key names, and the values differ.
// Section 2: other forms of the program's operator, `cert=0`.
// Section 3: complete, the operator found cannot take a category and `0`, or
// is declared after the class.
// Section 4: conservative, the operator is not chosen, or reads nothing.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-compare-result.refs

template <int N> struct I { static constexpr int n = N; };
namespace std {
struct zero { constexpr zero(int) {} };
struct strong_ordering {
  signed char v;
  static const strong_ordering less, equal, greater, equivalent;
  friend constexpr bool operator==(strong_ordering a, zero) { return a.v == 0; }
  friend constexpr bool operator<(strong_ordering a, zero) { return a.v < 0; }
  friend constexpr bool operator>(strong_ordering a, zero) { return a.v > 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1}, strong_ordering::equivalent{0};
}

// 1.
namespace mem1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace mem2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace memabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
constexpr bool used = Op{1} < Op{1};
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace memabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
constexpr bool used = Op{1} < Op{1};
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace fri1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace fri2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace friabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator<(const Op &) const = default; };
constexpr bool used = Op{1} < Op{1};
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace friabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator<(const Op &) const = default; };
constexpr bool used = Op{1} < Op{1};
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace neqmem1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqmem2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace neqmemabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqmemabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace neqfri1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqfri2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace neqfriabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqfriabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool operator!=(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace clsmem1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace clsmem2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace clsmemabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace clsmemabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace clsfri1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace clsfri2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace clsfriabove1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace clsfriabove2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Z { constexpr Z(int) {} };
constexpr bool operator!=(std::strong_ordering, Z) { return noexcept(W<long>()); }
struct Op { int m, n; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; };
constexpr bool used = (Op{1, 2} <=> Op{2, 1}).v < 0;
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}

// 2.
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
namespace exact {
constexpr bool operator<(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace reference {
constexpr bool operator<(const std::strong_ordering &, long) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace bothtypes {
template <class X, class Y> constexpr bool operator<(X, Y) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace named {
namespace q { constexpr bool operator<(std::strong_ordering, int) { return noexcept(W<long>()); } }
using q::operator<;
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace greater {
template <class X> constexpr bool operator>(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator>(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} > Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} > Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} > Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace equal {
constexpr bool operator==(std::strong_ordering, int) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}

// 3.
struct No {};
template <class X> struct Sp {};
enum class En { a };
namespace otherclass {
constexpr bool operator<(No, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace othertemplate {
template <class X> constexpr bool operator<(const Sp<X> &, const X &) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace enumeration {
constexpr bool operator<(En, En) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace otheroperator {
template <class X> constexpr bool operator>(const X &, int) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace secondclass {
constexpr bool operator<(const std::strong_ordering &, const No &) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace secondconverts {
struct Z { constexpr Z(int) {} };
template <class X> constexpr bool operator<(const X &, const Z &) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqtemplate {
template <class X> constexpr bool operator!=(const X &, const Sp<X> &) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace after {
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class X> constexpr bool operator<(const X &, int) { return noexcept(W<long>()); }
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}

// 4.
namespace notchosen {
constexpr bool operator<(std::strong_ordering, int *) { return noexcept(W<long>()); }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace neqother {
constexpr bool operator!=(std::strong_ordering, No) { return noexcept(W<long>()); }
struct Op { int m, n; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> constexpr T t = ((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<((Op{1, 2} <=> Op{2, 1}).v < 0) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace clean {
template <class X> constexpr bool operator<(const X &, int) { return true; }
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (Op{1} < Op{1}) ? 1 : 2;
template <class T> constexpr T t = (Op{1} < Op{1}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{1} < Op{1}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
