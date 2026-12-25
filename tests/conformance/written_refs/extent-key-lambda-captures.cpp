// The initializers of a lambda's captures are evaluated where the lambda is
// (WP-5824, spec/ast.md §18.14.11): in the body of a function that a key or
// a variable's initializer calls they are walked with that body.
// Sections 1 and 2 are one program in two versions; they differ in an explicit
// specialization no row or key names, and the values differ: every reader is
// `cert=0` in both. Section 3: complete, nothing to charge.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-key-lambda-captures.refs

template <int N> struct I { static constexpr int n = N; };

// 1.
namespace v1 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
struct Mb { bool b = false; constexpr Mb() {} constexpr Mb(const Mb &) : b(noexcept(W<long>())) {} };
constexpr Mb src{};
namespace init {
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return [m = rd()] { return m; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
namespace direct {
constexpr int g() { return [m = noexcept(W<long>())] { return m; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
namespace copied {
constexpr int g() { return [m = src] { return m.b; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
namespace named {
constexpr int g() { Mb s; return [s] { return s.b; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
namespace object {
struct O { bool b = false; constexpr O() {} constexpr O(const O &) : b(noexcept(W<long>())) {}
  constexpr int f() const { return [*this] { return b; }() ? 1 : 2; } };
constexpr int g() { return O().f(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
namespace inner {
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return [] { return [m = rd()] { return m; }(); }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 2 && ri::n == 2 && k::n == 2);
}
}

// 2.
namespace v2 {
template <class V> struct W { W() noexcept(sizeof(V) == 1); };
template <> struct W<long> { W() noexcept; };
struct Mb { bool b = false; constexpr Mb() {} constexpr Mb(const Mb &) : b(noexcept(W<long>())) {} };
constexpr Mb src{};
namespace init {
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return [m = rd()] { return m; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
namespace direct {
constexpr int g() { return [m = noexcept(W<long>())] { return m; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
namespace copied {
constexpr int g() { return [m = src] { return m.b; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
namespace named {
constexpr int g() { Mb s; return [s] { return s.b; }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
namespace object {
struct O { bool b = false; constexpr O() {} constexpr O(const O &) : b(noexcept(W<long>())) {}
  constexpr int f() const { return [*this] { return b; }() ? 1 : 2; } };
constexpr int g() { return O().f(); }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
namespace inner {
constexpr bool rd() { return noexcept(W<long>()); }
constexpr int g() { return [] { return [m = rd()] { return m; }(); }() ? 1 : 2; }
template <class T> constexpr T t = g();
template <class T> constexpr int i = g();
template <class T> using RT = I<t<T>>;
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using rt = RT<int>;
using ri = RI<int>;
using k = K<int>;
static_assert(rt::n == 1 && ri::n == 1 && k::n == 1);
}
}

// 3.
namespace clean {
struct Mb { bool b = false; constexpr Mb() {} constexpr Mb(const Mb &) : b(true) {} };
constexpr bool rd() { return true; }
namespace value {
constexpr int g() { int a = 1; return [a, b = 2] { return a + b; }(); }
template <class T> constexpr int i = g();
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using ri = RI<int>;
using k = K<int>;
static_assert(ri::n == 3 && k::n == 3);
}
namespace init {
constexpr int g() { return [m = rd()] { return m; }() ? 3 : 2; }
template <class T> constexpr int i = g();
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using ri = RI<int>;
using k = K<int>;
static_assert(ri::n == 3 && k::n == 3);
}
namespace copied {
constexpr int g() { Mb s; return [s] { return s.b; }() ? 3 : 2; }
template <class T> constexpr int i = g();
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using ri = RI<int>;
using k = K<int>;
static_assert(ri::n == 3 && k::n == 3);
}
namespace reference {
constexpr int g() { int a = 3; return [&a] { return a; }(); }
template <class T> constexpr int i = g();
template <class T> using RI = I<i<T>>;
template <class T> using K = I<g()>;
using ri = RI<int>;
using k = K<int>;
static_assert(ri::n == 3 && k::n == 3);
}
}
