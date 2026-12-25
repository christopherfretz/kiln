// A defaulted comparison with an explicit object parameter taken by value
// copies its operand (WP-5824, spec/ast.md §18.14.11): charged in both
// versions, without and with a use above.
//@ std: c++23
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-compare-this.refs

template <int N> struct I { static constexpr int n = N; };
namespace self1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  bool operator==(this Op, Op) = default;
  bool operator!=(const Op &) const = default;
};
constexpr Op a(1), b(5);
template <class T> constexpr int i = (!(a != b)) ? 1 : 2;
template <class T> constexpr T t = (!(a != b)) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(a != b)) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace self2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  bool operator==(this Op, Op) = default;
  bool operator!=(const Op &) const = default;
};
constexpr Op a(1), b(5);
template <class T> constexpr int i = (!(a != b)) ? 1 : 2;
template <class T> constexpr T t = (!(a != b)) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(a != b)) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace selfu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  bool operator==(this Op, Op) = default;
  bool operator!=(const Op &) const = default;
};
constexpr Op a(1), b(5);
constexpr bool used = !(a != b);
template <class T> constexpr int i = (!(a != b)) ? 1 : 2;
template <class T> constexpr T t = (!(a != b)) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(a != b)) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace selfu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  bool operator==(this Op, Op) = default;
  bool operator!=(const Op &) const = default;
};
constexpr Op a(1), b(5);
constexpr bool used = !(a != b);
template <class T> constexpr int i = (!(a != b)) ? 1 : 2;
template <class T> constexpr T t = (!(a != b)) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(a != b)) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
