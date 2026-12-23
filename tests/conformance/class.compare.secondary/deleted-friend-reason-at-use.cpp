// [class.compare.secondary]/2: the use of a deleted friend comparison names the
// real reason: the operators it would choose from are ambiguous, or the
// member it would call is deleted (WP-5610). clang words the use as
// "overload resolution selected deleted operator" and gives no reason there.
//@ verify
//@ std: c++20
//@ args: -Wno-defaulted-function-deleted
//@ skip(clang): the text at the use differs (WP-5621)
#include "../cmp.categories/Inputs/compare.h"
namespace ne_ambiguous {
struct L { int v;
  bool operator==(const L&) const;
  // expected-note@-1 {{candidate function}}
  friend bool operator==(const L&, const L&);
  // expected-note@-1 {{candidate function}}
  friend bool operator!=(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
};
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace ne_deleted {
struct L { int v;
  bool operator==(const L&) const = delete;
  // expected-note@-1 {{'operator==' has been explicitly marked deleted here}}
  friend bool operator!=(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function}}
};
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace ne_template {
template <class T> struct S { T v;
  bool operator==(const S&) const = delete;
  // expected-note@-1 {{'operator==' has been explicitly marked deleted here}}
  friend bool operator!=(const S&, const S&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator!=' is implicitly deleted because it would invoke a deleted comparison function}}
};
using L = S<int>;
bool use(const L& a, const L& b) { return a != b; }
// expected-error@-1 {{object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace lt_ambiguous {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const;
  // expected-note@-1 {{candidate function}}
  friend std::strong_ordering operator<=>(const L&, const L&);
  // expected-note@-1 {{candidate function}}
  friend bool operator<(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator<' is implicitly deleted because implied comparison is ambiguous}}
};
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace lt_deleted {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  friend bool operator<(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator<' is implicitly deleted because it would invoke a deleted comparison function}}
};
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace lt_template {
template <class T> struct S { T v;
  std::strong_ordering operator<=>(const S&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  friend bool operator<(const S&, const S&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator<' is implicitly deleted because it would invoke a deleted comparison function}}
};
using L = S<int>;
bool use(const L& a, const L& b) { return a < b; }
// expected-error@-1 {{object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator<' is implicitly deleted}}
}
namespace ge_ambiguous {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const;
  // expected-note@-1 {{candidate function}}
  friend std::strong_ordering operator<=>(const L&, const L&);
  // expected-note@-1 {{candidate function}}
  friend bool operator>=(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because implied comparison is ambiguous}}
};
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace ge_deleted {
struct L { int v;
  std::strong_ordering operator<=>(const L&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  friend bool operator>=(const L&, const L&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
};
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' cannot be compared because its 'operator>=' is implicitly deleted}}
}
namespace ge_template {
template <class T> struct S { T v;
  std::strong_ordering operator<=>(const S&) const = delete;
  // expected-note@-1 {{'operator<=>' has been explicitly marked deleted here}}
  friend bool operator>=(const S&, const S&) = default;
  // expected-note@-1 {{explicitly defaulted function was implicitly deleted here}}
  // expected-note@-2 {{defaulted 'operator>=' is implicitly deleted because it would invoke a deleted comparison function}}
};
using L = S<int>;
bool use(const L& a, const L& b) { return a >= b; }
// expected-error@-1 {{object of type 'const L' (aka 'const S<int>') cannot be compared because its 'operator>=' is implicitly deleted}}
}
