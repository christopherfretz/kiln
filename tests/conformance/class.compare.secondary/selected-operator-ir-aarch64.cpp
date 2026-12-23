// [class.compare.secondary]/2: the body of a defaulted `!=` or `<` calls the
// `==` or `<=>` overload resolution selects among a member, a non-member
// declared before the class, a hidden friend and a template (WP-5610). On AArch64.
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#include "../cmp.categories/Inputs/compare.h"
struct Member {
  bool operator==(const Member&) const;
  bool operator!=(const Member&) const = default;
};
struct Friend {
  bool operator==(const Friend&) const;
  friend bool operator!=(const Friend&, const Friend&) = default;
};
struct Before;
bool operator==(const Before&, const Before&);
std::strong_ordering operator<=>(const Before&, const Before&);
struct Before {
  bool operator!=(const Before&) const = default;
  bool operator<(const Before&) const = default;
};
struct Hidden {
  friend std::strong_ordering operator<=>(const Hidden&, const Hidden&);
  friend bool operator<(const Hidden&, const Hidden&) = default;
};
template <class T> bool operator==(const T&, const T&);
struct Template { bool operator!=(const Template&) const = default; };
// The non-template is the better match.
struct Both;
bool operator==(const Both&, const Both&);
struct Both { bool operator!=(const Both&) const = default; };
bool member(const Member& a, const Member& b) { return a != b; }
bool friend_(const Friend& a, const Friend& b) { return a != b; }
bool before(const Before& a, const Before& b) { return a != b && a < b; }
bool hidden(const Hidden& a, const Hidden& b) { return a < b; }
bool template_(const Template& a, const Template& b) { return a != b; }
bool both(const Both& a, const Both& b) { return a != b; }
