// [expr.const]/18-19: clang-parity accepted cases whose bodies reference a
// `consteval` or escalated immediate function at runtime (non-constexpr
// out-of-line defaulted comparisons via `EscClass::Tolerate`, and external
// non-inline out-of-line defaulted constructors untracked by
// `undefined_use_tracked`). Accepted by sema like clang 19/22; like clang and
// GCC, these fail to link at `-O0` (`docs/status/deviations.md`, WP-4977).
//@ expect: compile-ok
//@ std: c++23

consteval int sq(int x) { return x * x; }
int g;

// 1. Non-constexpr out-of-line defaulted operator== (plain class and class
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

// 2. External, non-inline out-of-line defaulted constructor used before its
//    definition: the use is not tracked (matches clang 19/22 and GCC).
struct ExtOutOfLineCtor {
  int x = sq(g);
  ExtOutOfLineCtor();
};
ExtOutOfLineCtor make_ext_ctor() { return ExtOutOfLineCtor(); }
ExtOutOfLineCtor::ExtOutOfLineCtor() = default;
