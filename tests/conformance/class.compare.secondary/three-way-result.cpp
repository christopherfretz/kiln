// [class.compare.secondary]/2, Example 1: a defaulted `<` or `>=` whose `<=>`
// gives a class without comparison operators, or void, is deleted, so only its
// use is ill-formed (WP-5610).
//@ expect: compile-fail
//@ diag: 25:12 error "object of type 'const X1' cannot be compared because its 'operator<' is implicitly deleted"
//@ diag: 25:21 error "object of type 'const X2' cannot be compared because its 'operator>=' is implicitly deleted"
//@ diag: 25:31 error "object of type 'const V1' cannot be compared because its 'operator<' is implicitly deleted"
//@ diag: 25:40 error "object of type 'const V2' cannot be compared because its 'operator>=' is implicitly deleted"
//@ diag: 25:50 error "object of type 'const C' cannot be compared because its 'operator<' is implicitly deleted"
//@ std: c++20
//@ skip(clang): clang diagnoses the body it builds at the use
#include "../cmp.categories/Inputs/compare.h"
struct X {};
struct X1; X operator<=>(const X1&, const X1&);
struct X1 { int v; bool operator<(const X1&) const = default; };
struct X2; X operator<=>(const X2&, const X2&);
struct X2 { int v; bool operator>=(const X2&) const = default; };
struct V1; void operator<=>(const V1&, const V1&);
struct V1 { int v; bool operator<(const V1&) const = default; };
struct V2; void operator<=>(const V2&, const V2&);
struct V2 { int v; bool operator>=(const V2&) const = default; };
struct HasNoLessThan {};
struct C { friend HasNoLessThan operator<=>(const C&, const C&); bool operator<(const C&) const = default; };
bool use(const X1& a, const X2& b, const V1& c, const V2& d, const C& e) {
  return a < a || b >= b || c < c || d >= d || e < e;
}
