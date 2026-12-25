// The member names of an offsetof in a partial specialization's argument
// list are recorded once, by the parse. Checking that the partial is more
// specialized than the primary template substitutes the argument with no
// instantiation open and records nothing (WP-5613).
// [support.types.layout]/1, [temp.spec.partial.general]/9.2.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: partial-arg-offsetof.refs

struct In { int c; int d[4]; };
struct S { int a; In b[3]; };
struct No {};

template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)__builtin_offsetof(T, a))> {
  static constexpr int v = 1;
};
static_assert(P<S>::v == 1);
static_assert(P<No>::v == 0);

// A nested designator with subscripts, on a variable template.
template <class T, class = void> constexpr int V = 0;
template <class T>
constexpr int V<T, decltype((void)__builtin_offsetof(T, b[1].d[2]))> = 1;
static_assert(V<S> == 1);

// The operand is not dependent, a subscript is: `b` names S::b, `c` In::c.
template <class T, class = void> struct Q { static constexpr int v = 0; };
template <class T>
struct Q<T, decltype((void)__builtin_offsetof(S, b[sizeof(T) - sizeof(T)].c))> {
  static constexpr int v = 1;
};
static_assert(Q<S>::v == 1);
