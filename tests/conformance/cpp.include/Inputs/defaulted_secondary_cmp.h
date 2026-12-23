// Defaulted secondary comparisons whose `==` or `<=>` is a member or a
// non-member declared before the class (WP-5610). `who` names the operator.
#pragma once
#include "../../cmp.categories/Inputs/compare.h"
namespace sc {
inline int who;
struct friend_member {
  int v;
  bool operator==(const friend_member& o) const { who = 1; return v == o.v; }
  friend bool operator!=(const friend_member&, const friend_member&) = default;
};
struct before;
bool operator==(const before&, const before&);
std::strong_ordering operator<=>(const before&, const before&);
struct before {
  int v;
  bool operator!=(const before&) const = default;
  bool operator<(const before&) const = default;
};
inline bool operator==(const before& a, const before& b) { who = 2; return a.v == b.v; }
inline std::strong_ordering operator<=>(const before& a, const before& b) { who = 3; return a.v <=> b.v; }
struct outside { int v; bool operator!=(const outside&) const; };
inline bool operator==(const outside& a, const outside& b) { who = 4; return a.v == b.v; }
inline bool outside::operator!=(const outside&) const = default;
// Deleted in each reading: no `==`.
struct none { int v; };
template <class T> concept has_ne = requires(const T& a) { a != a; };
}
