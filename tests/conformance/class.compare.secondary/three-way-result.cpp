// [class.compare.secondary]/2: a defaulted `<` or `>=` whose `<=>` gives a
// class without comparison operators, or void, is ill-formed where it is
// defined (WP-5610).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 13 error "invalid operands to binary expression ('X' and 'int')"
//@ diag: 15 error "invalid operands to binary expression ('X' and 'int')"
//@ diag: 17 error "invalid operands to binary expression ('void' and 'int')"
//@ diag: 19 error "invalid operands to binary expression ('void' and 'int')"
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
bool use(const X1& a, const X2& b, const V1& c, const V2& d) { return a < a || b >= b || c < c || d >= d; }
