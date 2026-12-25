// A defaulted comparison in the initializer of a variable (WP-5824, spec/ast.md
// §18.14.11). Its body exists only after a use outside a template, so a
// variable's initializer charges for the comparison from its class alone:
// whatever the variable's type, and whether the unit uses the comparison
// above the reader, below it or not at all.
// Section 1: `cert=0` in both versions of each program. They differ in an
// explicit specialization no row or key names, and the values differ. A key
// that evaluates the comparison itself (`K`) walks its body.
// Section 2: the forms that reach a member's own operator.
// Section 3: complete, the comparison is built-in throughout.
// Section 4: conservative, the operators run read nothing.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-var-init-compare.refs

template <int N> struct I { static constexpr int n = N; };
namespace std {
struct strong_ordering {
  signed char v;
  static const strong_ordering less, equal, greater, equivalent;
  friend constexpr bool operator==(strong_ordering a, int) { return a.v == 0; }
  friend constexpr bool operator<(strong_ordering a, int) { return a.v < 0; }
};
inline constexpr strong_ordering strong_ordering::less{-1}, strong_ordering::equal{0},
    strong_ordering::greater{1}, strong_ordering::equivalent{0};
}

// 1.
namespace none1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && rd::n == 2 && rs::n == 2 && rc::n == 2 && k::n == 2);
}
namespace none2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && rd::n == 1 && rs::n == 1 && rc::n == 1 && k::n == 1);
}
namespace above1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
constexpr bool used = Op{} == Op{};
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && rd::n == 2 && rs::n == 2 && rc::n == 2 && k::n == 2);
}
namespace above2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
constexpr bool used = Op{} == Op{};
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && rd::n == 1 && rs::n == 1 && rc::n == 1 && k::n == 1);
}
namespace below1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
constexpr bool used = Op{} == Op{};
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && rd::n == 2 && rs::n == 2 && rc::n == 2 && k::n == 2);
}
namespace below2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> constexpr T d = (Op{} == Op{}) ? 1 : 2;
template <class T> struct S { static constexpr int m = (Op{} == Op{}) ? 1 : 2; };
constexpr int f() { return i<char>; }
template <class T> constexpr T c = f();
constexpr bool used = Op{} == Op{};
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using RD = I<d<T>>;
template <class T> using RS = I<S<T>::m>;
template <class T> using RC = I<c<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using rd = RD<int>;
using rs = RS<int>;
using rc = RC<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && rd::n == 1 && rs::n == 1 && rc::n == 1 && k::n == 1);
}

// 2.
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
namespace rewritten {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace notequal {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; bool operator==(const Op &) const = default; bool operator!=(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace owneq {
struct Op {
  constexpr bool operator==(const Op &) const { return noexcept(W<long>()); }
  bool operator!=(const Op &) const = default;
};
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace friends {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m; friend bool operator==(const Op &, const Op &) = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace base {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op : Mb { bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace array {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct Op { Mb m[2]; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace nested {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
struct In { Mb m; bool operator==(const In &) const = default; };
struct Op { In m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace member {
struct Mb { constexpr bool operator==(const Mb &) const { return noexcept(W<long>()); } };
template <class U> struct Ot { U m; bool operator==(const Ot &) const = default; };
using Op = Ot<Mb>;
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace enumeration {
enum class E { a };
constexpr bool operator==(E, E) { return noexcept(W<long>()); }
struct Op { E m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace threeway {
struct Mb {
  constexpr std::strong_ordering operator<=>(const Mb &) const {
    return noexcept(W<long>()) ? std::strong_ordering::equal : std::strong_ordering::less;
  }
};
struct Op { Mb m; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{} <=> Op{}) == 0) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace less {
struct Mb {
  constexpr std::strong_ordering operator<=>(const Mb &) const {
    return noexcept(W<long>()) ? std::strong_ordering::equal : std::strong_ordering::less;
  }
};
struct Op { Mb m; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} < Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}
namespace lessdef {
struct Mb {
  constexpr std::strong_ordering operator<=>(const Mb &) const {
    return noexcept(W<long>()) ? std::strong_ordering::equal : std::strong_ordering::less;
  }
};
struct Op { Mb m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} < Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 2 && rt::n == 2);
}

// 3.
namespace ints {
struct Op { int m; char c[3]; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace pointers {
struct X;
struct Op { X *p; int X::*q; double d; decltype(nullptr) z; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace empty {
struct Op { bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace intsnot {
struct Op { int m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace intsnotdef {
struct Op { int m; bool operator==(const Op &) const = default; bool operator!=(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace intsway {
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = ((Op{} <=> Op{}) == 0) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace intsless {
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} < Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace intslessdef {
struct Op { int m; std::strong_ordering operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} < Op{})) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}

// 4.
namespace clean {
struct Mb { constexpr bool operator==(const Mb &) const { return true; } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace cleanin {
struct In { int i; bool operator==(const In &) const = default; };
struct Op { In m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
namespace cleanenum {
enum class E { a };
struct Op { E m; bool operator==(const Op &) const = default; };
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = i<char>;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
using ri = RI<int>;
using rt = RT<int>;
static_assert(ri::n == 1 && rt::n == 1);
}
// The alias writes the comparison: `K` has no dependent operand and is charged
// from the class, `D` evaluates it itself and walks the body.
namespace cleankey {
struct Mb { constexpr bool operator==(const Mb &) const { return true; } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
template <class T> using D = I<(T{} == T{}) ? 1 : 2>;
using k = K<int>;
using d = D<Op>;
static_assert(k::n == 1 && d::n == 1);
}

// 5. Bodies outside the members: the result converted to the operator's own
// return type, a parameter copied by value (`!=` copies into the `==` it
// calls), a user's `<=>` over an `int` read through a defaulted `<`, and an
// inherited `==` read through a defaulted `!=`. Two versions, without and
// with a use above (`u`).
namespace retclass1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; };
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
namespace retclass2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; };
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
namespace retclassu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; };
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
namespace retclassu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; };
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
namespace retsecond1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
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
namespace retsecond2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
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
namespace retsecondu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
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
namespace retsecondu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct RC {
  bool k;
  constexpr RC(std::strong_ordering) : k(rd()) {}
  friend constexpr bool operator<(RC a, int) { return a.k; }
  friend constexpr bool operator!=(RC, int) { return false; }
};
struct Op { int m; RC operator<=>(const Op &) const = default; bool operator<(const Op &) const = default; };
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
namespace byvalue1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
};
constexpr Op a(1), b(5);
template <class T> constexpr int i = (a == b) ? 1 : 2;
template <class T> constexpr T t = (a == b) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(a == b) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace byvalue2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
};
constexpr Op a(1), b(5);
template <class T> constexpr int i = (a == b) ? 1 : 2;
template <class T> constexpr T t = (a == b) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(a == b) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace byvalueu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
};
constexpr Op a(1), b(5);
constexpr bool used = a == b;
template <class T> constexpr int i = (a == b) ? 1 : 2;
template <class T> constexpr T t = (a == b) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(a == b) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace byvalueu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
};
constexpr Op a(1), b(5);
constexpr bool used = a == b;
template <class T> constexpr int i = (a == b) ? 1 : 2;
template <class T> constexpr T t = (a == b) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(a == b) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace byvaluene1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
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
namespace byvaluene2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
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
namespace byvalueneu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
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
namespace byvalueneu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr Op(int i) : m(i) {}
  constexpr Op(const Op &o) : m(rd() ? 0 : o.m) {}
  friend bool operator==(Op, Op) = default;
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
namespace ownway1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr std::strong_ordering operator<=>(const Op &) const {
    return rd() ? std::strong_ordering::less : std::strong_ordering::equal;
  }
  bool operator<(const Op &) const = default;
};
template <class T> constexpr int i = (Op{} < Op{}) ? 1 : 2;
template <class T> constexpr T t = (Op{} < Op{}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{} < Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace ownway2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr std::strong_ordering operator<=>(const Op &) const {
    return rd() ? std::strong_ordering::less : std::strong_ordering::equal;
  }
  bool operator<(const Op &) const = default;
};
template <class T> constexpr int i = (Op{} < Op{}) ? 1 : 2;
template <class T> constexpr T t = (Op{} < Op{}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{} < Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace ownwayu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr std::strong_ordering operator<=>(const Op &) const {
    return rd() ? std::strong_ordering::less : std::strong_ordering::equal;
  }
  bool operator<(const Op &) const = default;
};
constexpr bool used = Op{} < Op{};
template <class T> constexpr int i = (Op{} < Op{}) ? 1 : 2;
template <class T> constexpr T t = (Op{} < Op{}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{} < Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace ownwayu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Op {
  int m;
  constexpr std::strong_ordering operator<=>(const Op &) const {
    return rd() ? std::strong_ordering::less : std::strong_ordering::equal;
  }
  bool operator<(const Op &) const = default;
};
constexpr bool used = Op{} < Op{};
template <class T> constexpr int i = (Op{} < Op{}) ? 1 : 2;
template <class T> constexpr T t = (Op{} < Op{}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{} < Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace inherited1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Ba { constexpr bool operator==(const Ba &) const { return rd(); } };
struct Op : Ba { bool operator!=(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{} != Op{})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{} != Op{})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace inherited2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Ba { constexpr bool operator==(const Ba &) const { return rd(); } };
struct Op : Ba { bool operator!=(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{} != Op{})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{} != Op{})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace inheritedu1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
constexpr bool rd() { return noexcept(W<long>()); }
struct Ba { constexpr bool operator==(const Ba &) const { return rd(); } };
struct Op : Ba { bool operator!=(const Op &) const = default; };
constexpr bool used = !(Op{} != Op{});
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{} != Op{})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{} != Op{})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 2 && rt::n == 2 && k::n == 2);
}
namespace inheritedu2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
constexpr bool rd() { return noexcept(W<long>()); }
struct Ba { constexpr bool operator==(const Ba &) const { return rd(); } };
struct Op : Ba { bool operator!=(const Op &) const = default; };
constexpr bool used = !(Op{} != Op{});
template <class T> constexpr int i = (!(Op{} != Op{})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{} != Op{})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{} != Op{})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}

// 6. A friend `==` or `<=>` over built-in members is one operator: complete.
// In `friendmember` only `RI` is: the other two read an instantiated function.
namespace friendne {
struct Op { int m; friend bool operator==(const Op &, const Op &) = default; bool operator!=(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{1} != Op{1})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace friendboth {
struct Op { int m; friend bool operator==(const Op &, const Op &) = default; friend bool operator!=(const Op &, const Op &) = default; };
template <class T> constexpr int i = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{1} != Op{1})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace friendless {
struct Op { int m; friend std::strong_ordering operator<=>(const Op &, const Op &) = default; bool operator<(const Op &) const = default; };
template <class T> constexpr int i = (!(Op{1} < Op{1})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{1} < Op{1})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{1} < Op{1})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace friendmember {
template <class X> struct Ot { X m; friend bool operator==(const Ot &, const Ot &) = default; bool operator!=(const Ot &) const = default; };
using Op = Ot<int>;
template <class T> constexpr int i = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> constexpr T t = (!(Op{1} != Op{1})) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(!(Op{1} != Op{1})) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}

// 7. Conservative as in section 4, in the same way with a use above, and for
// a key that reaches the comparison through a function (`F`) or a concept (`S`).
namespace cleanabove {
struct Mb { constexpr bool operator==(const Mb &) const { return true; } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
constexpr bool used = Op{} == Op{};
template <class T> constexpr int i = (Op{} == Op{}) ? 1 : 2;
template <class T> constexpr T t = (Op{} == Op{}) ? 1 : 2;
template <class T> using RI = I<i<T>>;
template <class T> using RT = I<t<T>>;
template <class T> using K = I<(Op{} == Op{}) ? 1 : 2>;
using ri = RI<int>;
using rt = RT<int>;
using k = K<int>;
static_assert(ri::n == 1 && rt::n == 1 && k::n == 1);
}
namespace cleanfn {
struct Mb { constexpr bool operator==(const Mb &) const { return true; } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
constexpr bool fn() { return Op{} == Op{}; }
template <class U> concept C = (Op{} == Op{});
template <class T> using F = I<fn() ? 1 : 2>;
template <class T> using S = I<C<T> ? 1 : 2>;
using f = F<int>;
using s = S<int>;
static_assert(f::n == 1 && s::n == 1);
}
namespace cleanfnabove {
struct Mb { constexpr bool operator==(const Mb &) const { return true; } };
struct Op { Mb m; bool operator==(const Op &) const = default; };
constexpr bool used = Op{} == Op{};
constexpr bool fn() { return Op{} == Op{}; }
template <class U> concept C = (Op{} == Op{});
template <class T> using F = I<fn() ? 1 : 2>;
template <class T> using S = I<C<T> ? 1 : 2>;
using f = F<int>;
using s = S<int>;
static_assert(f::n == 1 && s::n == 1);
}
