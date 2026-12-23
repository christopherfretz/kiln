// [class.compare.secondary]/2: a defaulted friend comparison whose `==` or
// `<=>` is a member, or a non-member declared before the class, is defined,
// not deleted, and draws no -Wdefaulted-function-deleted (WP-5610, WP-4943).
//@ verify
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
// expected-no-diagnostics
struct Y { bool operator==(const Y&) const = default; friend bool operator!=(const Y&, const Y&) = default; };
struct Written {
  int v;
  bool operator==(const Written& o) const { return v == o.v; }
  friend bool operator!=(const Written&, const Written&) = default;
};
struct Before;
bool operator==(const Before&, const Before&);
struct Before { int v; friend bool operator!=(const Before&, const Before&) = default; };
struct Hidden {
  int v;
  friend bool operator==(const Hidden&, const Hidden&) = default;
  friend bool operator!=(const Hidden&, const Hidden&) = default;
};
struct Spaceship {
  int v;
  auto operator<=>(const Spaceship&) const = default;
  friend bool operator!=(const Spaceship&, const Spaceship&) = default;
  friend bool operator<(const Spaceship&, const Spaceship&) = default;
  friend bool operator<=(const Spaceship&, const Spaceship&) = default;
  friend bool operator>(const Spaceship&, const Spaceship&) = default;
  friend bool operator>=(const Spaceship&, const Spaceship&) = default;
};
