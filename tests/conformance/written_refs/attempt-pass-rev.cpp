// A `Deduction` attempt that substitutes a step without failure, followed
// by a same-identity attempt that fails there, marks the failed key
// diverged when it commits (WP-5001, spec/ast.md §18.14.12): the reverse
// of attempt-pass.cpp. Each `rN` succeeds at its first run; a declaration
// between the runs makes the second run fail.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-pass-rev.refs
namespace s1 { struct K {}; int toJSON(const K &, long); }
template <class T, class = decltype(toJSON(*(const T *)nullptr, 0))> constexpr bool r1(int) { return true; }
template <class T> constexpr bool r1(...) { return false; }
static_assert(r1<s1::K>(0), "first");
namespace s2 { struct K {}; int toJSON(const K &, long); }
namespace o2 { int toJSON(const s2::K &, unsigned); }
template <class T, class = decltype(toJSON(*(const T *)nullptr, 0))> constexpr bool r2(int) { return true; }
template <class T> constexpr bool r2(...) { return false; }
static_assert(r2<s2::K>(0), "first");
namespace s4 { struct K {}; int toJSON(const K &, long); }
template <class T, class = decltype(toJSON(*(const T *)nullptr, 0))> constexpr bool r4(int) { return true; }
template <class T> constexpr bool r4(...) { return false; }
static_assert(r4<s4::K>(0), "first");

// The second runs. Each follows a declaration that makes the step the
// first run passed fail; these come after the middle, so a split there
// carries the first runs' passes in a PCH prefix.

// r1: a new `toJSON` overload makes the call in the default template
// argument ambiguous, so the second run fails at the step the first
// passed.
namespace s1 {
int toJSON(const K &, unsigned);
} // namespace s1
static_assert(!r1<s1::K>(0), "second");

// r2: the same through a using-declaration that brings in the second
// candidate: the second run's lookup finds the using-shadow, and its
// overload resolution is ambiguous at the step the first run passed.
namespace s2 {
using o2::toJSON;
} // namespace s2
static_assert(!r2<s2::K>(0), "second");

// r4: a repeat that agrees: an unrelated declaration leaves the call
// viable, so nothing fails and nothing is committed. The passes of both
// runs are recorded, but no key has their identity, so none is marked.
namespace s4 {
struct L {};
int other(const L &);
} // namespace s4
static_assert(r4<s4::K>(0), "second");
