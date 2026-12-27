// A name in a requirement that fails without an entry to give it (`~nope`),
// in a partial specialization's argument, after `T::type` was recorded. The
// match rejected on the requirement's answer commits a failed key that counts
// a miss; the accepted one commits none (WP-5613).
// [expr.prim.req.general]/5, [temp.spec.partial.match], [class.dtor].
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: partial-arg-requires-unrowed-name.refs

template <class T> T dv();
struct S { using type = S; };

template <class T, class = void> struct yes { static constexpr int v = 0; };
template <class T>
struct yes<T, decltype((void)sizeof(int[requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> {
  static constexpr int v = 1;
};
static_assert(yes<S>::v == 0);

template <class T, class = void> struct no { static constexpr int v = 0; };
template <class T>
struct no<T, decltype((void)sizeof(int[!requires { typename T::type; dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> {
  static constexpr int v = 1;
};
static_assert(no<S>::v == 1);
