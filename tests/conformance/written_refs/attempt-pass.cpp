// A failed `Deduction` attempt followed by a same-identity attempt that
// succeeds marks the failed key diverged (WP-5001, spec/ast.md §18.14.12).
// Each `pN` fails at its first run; a declaration between the runs removes
// the cause, and the second run substitutes the failed step without
// failure.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-pass.refs
namespace s1 { struct K {}; constexpr int c(const K &); }
template <class T, int N = c(T{})> constexpr bool p1(int) { return true; }
template <class T> constexpr bool p1(...) { return false; }
static_assert(!p1<s1::K>(0), "first");
namespace s2 { struct K {}; auto r(const K &); }
template <class T, class = decltype(r(*(const T *)nullptr))> constexpr bool p2(int) { return true; }
template <class T> constexpr bool p2(...) { return false; }
static_assert(!p2<s2::K>(0), "first");
namespace s3 { struct K {}; int g(const K &, int); }
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool p3(int) { return true; }
template <class T> constexpr bool p3(...) { return false; }
static_assert(!p3<s3::K>(0), "first");
namespace s4 { struct K {}; template <class T> struct O {}; template <class T> int toJSON(const O<T> &); }
template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool p4(int) { return true; }
template <class T> constexpr bool p4(...) { return false; }
static_assert(!p4<s4::K>(0), "first");
namespace s5 { struct K {}; auto r(const K &); }
template <class T> using A5 = decltype(r(*(const T *)nullptr));
template <class T, class = A5<T>> constexpr bool p5(int) { return true; }
template <class T> constexpr bool p5(...) { return false; }
static_assert(!p5<s5::K>(0), "first");
namespace s6 { struct K {}; int g(const K &, int); }
template <class T> using A6 = decltype(g(*(const T *)nullptr));
template <class T, class = A6<T>> constexpr bool p6(int) { return true; }
template <class T> constexpr bool p6(...) { return false; }
static_assert(!p6<s6::K>(0), "first");
namespace s7 { struct K {}; auto r(const K &); }
template <class T> decltype(r(*(const T *)nullptr)) f7(T, int);
template <class T> constexpr bool p7(...) { return false; }
template <class T> constexpr auto p7(int) -> decltype(f7(T{}, 0), true) { return true; }
static_assert(!p7<s7::K>(0), "first");
namespace s8 { struct K {}; struct J {}; int toJSON(const J &); }
template <class T, class = decltype(toJSON(*(const T *)nullptr))> constexpr bool p8(int) { return true; }
template <class T> constexpr bool p8(...) { return false; }
static_assert(!p8<s8::K>(0) && p8<s8::J>(0), "first");
namespace s9 { struct K {}; int h(K); }
template <class T, class U> constexpr bool p9(decltype(h(T{}))) { return true; }
template <class T> constexpr bool p9(...) { return false; }
static_assert(!p9<s9::K>(0), "first");

// The second runs. Each follows a declaration that removes the cause of
// its first run's failure; these come after the middle, so a split there
// runs the first runs in a PCH prefix and these after it.

// p1: a `constexpr` function is defined, so `N = c(T{})` is constant and
// the default template argument substitutes.
namespace s1 {
constexpr int c(const K &) { return 0; }
} // namespace s1
static_assert(p1<s1::K>(0), "second");

// p2: an `auto` function is defined, so `decltype(r(...))` is formed.
namespace s2 {
auto r(const K &) { return 0; }
} // namespace s2
static_assert(p2<s2::K>(0), "second");

// p3: a redeclaration adds a default argument, so `g` becomes viable.
namespace s3 {
int g(const K &, int = 0);
} // namespace s3
static_assert(p3<s3::K>(0), "second");

// p4: a new `toJSON` overload makes the call viable.
namespace s4 {
int toJSON(const K &);
} // namespace s4
static_assert(p4<s4::K>(0), "second");

// p5, p6: p2 and p3 through an alias template default argument (the
// `Alias` key diverges by its own repeat, the `Deduction` key by the pass).
namespace s5 {
auto r(const K &) { return 0; }
} // namespace s5
static_assert(p5<s5::K>(0), "second");
namespace s6 {
int g(const K &, int = 0);
} // namespace s6
static_assert(p6<s6::K>(0), "second");

// p7: the `Signature` step, through a return type naming `r`.
namespace s7 {
auto r(const K &) { return 0; }
} // namespace s7
static_assert(p7<s7::K>(0), "second");

// p9: a redeclaration adds a default template argument, so the `Rejected`
// key (`U` neither deduced nor defaulted) is contradicted by the default's
// substitution at the same step.
template <class T, class U = int> constexpr bool p9(decltype(h(T{})));
static_assert(p9<s9::K>(0), "second");

// p8: repeats that agree stay complete. `p8<s8::K>` fails again at the
// same step after an unrelated declaration, and `p8<s8::J>` passes it
// again; the pass of `p8<s8::J>` has other arguments, so it does not touch
// the failed `p8<s8::K>` key.
namespace s8 {
struct L {};
int other(const L &);
} // namespace s8
static_assert(!p8<s8::K>(0) && p8<s8::J>(0), "second");
