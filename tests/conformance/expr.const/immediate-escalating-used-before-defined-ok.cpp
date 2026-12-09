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

// 6. Non-constexpr out-of-line defaulted operator== (plain class and class
//    template, used before or after definition) does not promote to an
//    immediate function (matches clang 19/22).
struct MEqOk {
  int v;
  consteval bool operator==(const MEqOk &) const { return true; }
};

struct NonConstexprEqBefore {
  MEqOk m;
  bool operator==(const NonConstexprEqBefore &) const;
};
bool use_nceq_before(NonConstexprEqBefore a, NonConstexprEqBefore b) { return a == b; }
bool NonConstexprEqBefore::operator==(const NonConstexprEqBefore &) const = default;

struct NonConstexprEqAfter {
  MEqOk m;
  bool operator==(const NonConstexprEqAfter &) const;
};
bool NonConstexprEqAfter::operator==(const NonConstexprEqAfter &) const = default;
bool use_nceq_after(NonConstexprEqAfter a, NonConstexprEqAfter b) { return a == b; }

template <class T>
struct TemplNonConstexprEqDefFirst {
  MEqOk m;
  bool operator==(const TemplNonConstexprEqDefFirst &) const;
};
template <class T>
bool TemplNonConstexprEqDefFirst<T>::operator==(const TemplNonConstexprEqDefFirst &) const = default;
bool use_tnceq_def_first(TemplNonConstexprEqDefFirst<int> a, TemplNonConstexprEqDefFirst<int> b) {
  return a == b;
}

template <class T>
struct TemplNonConstexprEqUseFirst {
  MEqOk m;
  bool operator==(const TemplNonConstexprEqUseFirst &) const;
};
bool use_tnceq_use_first(TemplNonConstexprEqUseFirst<int> a, TemplNonConstexprEqUseFirst<int> b) {
  return a == b;
}
template <class T>
bool TemplNonConstexprEqUseFirst<T>::operator==(const TemplNonConstexprEqUseFirst &) const = default;

struct MEqReadOk {
  int v;
  consteval bool operator==(const MEqReadOk &o) const { return v == o.v; }
};
struct NonConstexprReadEqAfter {
  MEqReadOk m;
  bool operator==(const NonConstexprReadEqAfter &) const;
};
bool NonConstexprReadEqAfter::operator==(const NonConstexprReadEqAfter &) const = default;
bool use_ncreq_after(NonConstexprReadEqAfter a, NonConstexprReadEqAfter b) { return a == b; }

struct NonConstexprFriendEqAfter {
  MEqOk m;
  friend bool operator==(const NonConstexprFriendEqAfter &, const NonConstexprFriendEqAfter &);
};
bool operator==(const NonConstexprFriendEqAfter &, const NonConstexprFriendEqAfter &) = default;
bool use_ncfeq_after(NonConstexprFriendEqAfter a, NonConstexprFriendEqAfter b) { return a == b; }

// 7. External, non-inline out-of-line defaulted constructor used before its
//    definition: the use is not tracked (matches clang 19/22 and GCC).
struct ExtOutOfLineCtor {
  int x = sq(g);
  ExtOutOfLineCtor();
};
ExtOutOfLineCtor make_ext_ctor() { return ExtOutOfLineCtor(); }
ExtOutOfLineCtor::ExtOutOfLineCtor() = default;
