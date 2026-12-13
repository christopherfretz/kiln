// [expr.const]/18, [dcl.constexpr]: valid cases where an immediate-escalating
// function is named before a later definition that does NOT escalate, or is
// only referenced in unevaluated / discarded contexts before an escalating
// definition, or participates in mutual recursion defined before use (WP-4977).
//@ expect: compile-ok
//@ std: c++23

consteval int sq(int x) { return x * x; }
int g;

// 1. Used before a later NON-escalating definition (NTTP, class-type NTTP,
//    constexpr variable initializer, runtime call): valid.
template <class T> constexpr int ok1(T);
template <class T> constexpr int ok2(T);
template <class T> constexpr int ok3(T);
template <class T> constexpr int ok4(T);

template <int (*)(int)> struct Y {};
template <int (&)(int)> struct YR {};
struct Holder { int (*fp)(int); };
template <Holder> struct W {};

Y<&ok1<int>> y1;
YR<ok1<int>> yr1;
W<Holder{&ok2<int>}> w2;
constexpr int (*p3)(int) = &ok3<int>;
int call_ok4() { return ok4<int>(1); }

template <class T> constexpr int ok1(T x) { return x + 1; }
template <class T> constexpr int ok2(T x) { return x + 2; }
template <class T> constexpr int ok3(T x) { return x + 3; }
template <class T> constexpr int ok4(T x) { return x + 4; }

// 2. Unevaluated operand before an escalating definition: valid (not odr-used).
template <class T> constexpr int esc_uneval(T);
using FnPtr = decltype(&esc_uneval<int>);
constexpr auto ptr_size = sizeof(&esc_uneval<int>);
template <class T> constexpr int esc_uneval(T) { return sq(g); }

// 3. Discarded `if constexpr (false)` branch before an escalating definition:
//    valid (not odr-used).
template <class T> constexpr int esc_discarded(T);
template <class T> int in_discarded() {
  if constexpr (false) {
    return esc_discarded<T>(0);
  }
  return 0;
}
int use_discarded = in_discarded<int>();
template <class T> constexpr int esc_discarded(T) { return sq(g); }

// 4. Default member initializer never used before an escalating definition:
//    valid (PotentiallyEvaluatedIfUsed, not odr-used until constructed).
template <class T> constexpr int esc_nsdmi_unused(T);
struct UnusedNsdmi { int (*p)(int) = &esc_nsdmi_unused<int>; };
template <class T> constexpr int esc_nsdmi_unused(T) { return sq(g); }

// 5. Mutually recursive constexpr templates defined before use, where one
//    escalates: valid when called in a constant-evaluable branch.
template <class T> constexpr int rec_b(T);
template <class T> constexpr int rec_a(T n) { return n > 0 ? rec_b(n - 1) : sq(g); }
template <class T> constexpr int rec_b(T n) { return n > 0 ? rec_a(n - 1) : 0; }
int use_rec = rec_a(1);
consteval int use_rec_ce() { return rec_a(1); }
static_assert(use_rec_ce() == 0);
