// A failed `Alias` substitution repeated after a new overload that the call
// discards by arity (WP-4997, spec/ast.md §18.14.12). `G<pa::K>` fails in
// `q`'s default template argument, then, after `g(const W2 &, int)` is
// declared, again in `r`'s. The second run is a production `Skip` repeat;
// under KILN_VERIFY_WRITTEN_REFS=1, which the written-refs runner sets, the
// verifier's shadow repeat records its rows and compares them with the
// committed key's. The repeat's route set adds only a candidate that
// requires two arguments for a one-argument call, so the shadow reports no
// mismatch: `cargo xtask written-refs census --suite conformance --check
// --verify` fails if `census-shadow-repeat-mismatches` rises.
// attempt-new-overload-memo.cpp covers the memoized replay.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-new-overload-shadow.refs

namespace pa {
struct K {};
struct W {};
struct W2 {};
int g(const W &);
} // namespace pa
template <class T> using G = decltype(g(*(const T *)nullptr));
template <class T, class = G<T>> constexpr bool q(int) { return true; }
template <class T> constexpr bool q(...) { return false; }
template <class T, class = G<T>> constexpr bool r(int) { return true; }
template <class T> constexpr bool r(...) { return false; }
bool a = q<pa::K>(0);
namespace pa {
int g(const W2 &, int);
}
bool b = r<pa::K>(0);
