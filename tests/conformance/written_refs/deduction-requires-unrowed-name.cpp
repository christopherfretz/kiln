// A name in a requirement that fails without an entry to give it (`~nope`),
// in a function template's signature or default argument, after `T::type` was
// recorded. No key encloses the call, so the failed deduction commits its own
// key, which counts a miss (WP-5613).
// [expr.prim.req.general]/5, [temp.deduct.general]/8, [class.dtor].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: deduction-requires-unrowed-name.refs

template <class T> T dv();
struct S { using type = S; };

template <class T>
constexpr auto sig(int) -> decltype(sizeof(int[requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1])) {
  return 1;
}
template <class T> constexpr int sig(...) { return 0; }
static_assert(sig<S>(0) == 0);
static_assert(sig<S>(0) == 0);

template <class T, class = decltype(sizeof(int[requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1]))>
constexpr int def(int) {
  return 1;
}
template <class T> constexpr int def(...) { return 0; }
static_assert(def<S>(0) == 0);

// The deduction that succeeds commits no key.
template <class T>
constexpr auto neg(int) -> decltype(sizeof(int[!requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1])) {
  return 1;
}
template <class T> constexpr int neg(...) { return 0; }
static_assert(neg<S>(0) == 1);
