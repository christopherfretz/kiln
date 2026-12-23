// [class.compare.secondary]/2, [over.match.best.general]/2: a member `==` or
// `<=>` whose parameter converts from the class is ambiguous with its own
// reversed form, so the defaulted secondary comparison is deleted, and the
// error at a use names the two forms. GCC 14 and 16.1 do the same. clang 19
// and 22 accept the use with -Wambiguous-reversed-operator, and that warning
// makes the first requires-expression false (WP-5610).
//@ verify
//@ std: c++20
//@ skip(clang): clang accepts the use with a warning
#include "../cmp.categories/Inputs/compare.h"
template <class T> concept not_equal = requires(const T& a) { a != a; };
template <class T> concept less = requires(const T& a) { a < a; };
namespace ne {
struct C;
struct Conv { Conv(const C&); };
struct C {
  bool operator==(Conv) const;
  // expected-note@-1 2 {{candidate function (with reversed parameter order)}}
  // expected-note@-2 2 {{candidate function}}
  bool operator!=(const C&) const = default;
  // expected-warning@-1 {{explicitly defaulted equality comparison operator is implicitly deleted}}
  // expected-note@-2 2 {{defaulted 'operator!=' is implicitly deleted because implied comparison is ambiguous}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
  // expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
};
static_assert(!not_equal<C>);
bool use(const C& a, const C& b) { return a != b; }
// expected-error@-1 {{object of type 'const C' cannot be compared because its 'operator!=' is implicitly deleted}}
}
namespace lt {
struct C;
struct Conv { Conv(const C&); };
struct C {
  std::strong_ordering operator<=>(Conv) const;
  // expected-note@-1 2 {{candidate function (with reversed parameter order)}}
  // expected-note@-2 2 {{candidate function}}
  bool operator<(const C&) const = default;
  // expected-warning@-1 {{explicitly defaulted relational comparison operator is implicitly deleted}}
  // expected-note@-2 2 {{defaulted 'operator<' is implicitly deleted because implied comparison is ambiguous}}
  // expected-note@-3 {{replace 'default' with 'delete'}}
  // expected-note@-4 {{explicitly defaulted function was implicitly deleted here}}
};
static_assert(!less<C>);
bool use(const C& a, const C& b) { return a < b; }
// expected-error@-1 {{object of type 'const C' cannot be compared because its 'operator<' is implicitly deleted}}
}
