// [class.compare.secondary]/2: the reason a deleted friend comparison gives is
// the one the comparison it stands for has when written out (WP-5610): a
// member and a friend are ambiguous, or the member is deleted. A class
// template draws no warning at the definition; its reason is in
// deleted-friend-reason-at-use.cpp.
//@ verify
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
namespace ne_ambiguous {
struct L { int v;
  bool operator==(const L&) const;
  // expected-note@-1 2 {{candidate function}}
  friend bool operator==(const L&, const L&);
  // expected-note@-1 2 {{candidate function}}
  friend bool operator!=(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return !(a == b); }
// expected-error@-1 {{use of overloaded operator '==' is ambiguous (with operand types 'const L' and 'const L')}}
}
namespace ne_deleted {
struct L { int v;
  bool operator==(const L&) const = delete;
  // expected-note@-1 {{'operator==' has been explicitly marked deleted here}}
  // expected-note@-2 2 {{candidate function}}
  friend bool operator!=(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return !(a == b); }
// expected-error@-1 {{overload resolution selected deleted operator '=='}}
}
namespace ne_template {
template <class T> struct S { T v;
  bool operator==(const S&) const = delete;
  // expected-note@-1 2 {{candidate function}}
  friend bool operator!=(const S&, const S&) = default;
};
using L = S<int>;
bool written(const L& a, const L& b) { return !(a == b); }
// expected-error@-1 {{overload resolution selected deleted operator '=='}}
}
namespace lt_ambiguous {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const;
  // expected-note@-1 2 {{candidate function}}
  friend std::strong_ordering operator<=>(const L&, const L&);
  // expected-note@-1 2 {{candidate function}}
  friend bool operator<(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator<' is implicitly deleted because implied comparison is ambiguous}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return (a <=> b) < 0; }
// expected-error@-1 {{use of overloaded operator '<=>' is ambiguous (with operand types 'const L' and 'const L')}}
}
namespace lt_deleted {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  // expected-note@-2 2 {{candidate function}}
  friend bool operator<(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator<' is implicitly deleted because it would invoke a deleted comparison function}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return (a <=> b) < 0; }
// expected-error@-1 {{overload resolution selected deleted operator '<=>'}}
}
namespace lt_template {
template <class T> struct S { T v;
  std::strong_ordering operator<=>(const S&) const = delete;
  // expected-note@-1 2 {{candidate function}}
  friend bool operator<(const S&, const S&) = default;
};
using L = S<int>;
bool written(const L& a, const L& b) { return (a <=> b) < 0; }
// expected-error@-1 {{overload resolution selected deleted operator '<=>'}}
}
namespace ge_ambiguous {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const;
  // expected-note@-1 2 {{candidate function}}
  friend std::strong_ordering operator<=>(const L&, const L&);
  // expected-note@-1 2 {{candidate function}}
  friend bool operator>=(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return (a <=> b) >= 0; }
// expected-error@-1 {{use of overloaded operator '<=>' is ambiguous (with operand types 'const L' and 'const L')}}
}
namespace ge_deleted {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  // expected-note@-2 2 {{candidate function}}
  friend bool operator>=(const L&, const L&) = default;
  // expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
  // expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
};
bool written(const L& a, const L& b) { return (a <=> b) >= 0; }
// expected-error@-1 {{overload resolution selected deleted operator '<=>'}}
}
namespace ge_template {
template <class T> struct S { T v;
  std::strong_ordering operator<=>(const S&) const = delete;
  // expected-note@-1 2 {{candidate function}}
  friend bool operator>=(const S&, const S&) = default;
};
using L = S<int>;
bool written(const L& a, const L& b) { return (a <=> b) >= 0; }
// expected-error@-1 {{overload resolution selected deleted operator '<=>'}}
}
