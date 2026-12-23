// [class.compare.secondary]/2: a defaulted `!=`, `<`, `<=`, `>` or `>=`
// calls the `==` or `<=>` overload resolution selects, however lookup finds
// it: a member, a hidden friend, a template or a non-member declared before
// the class (WP-5610). Each program tells which operator was called.
//@ expect: run
//@ std: c++23
#include "../cmp.categories/Inputs/compare.h"
extern "C" int printf(const char*, ...);
int bad;
void check_one(const char* op, const char* what, int got, int want) {
  if (got != want) { printf("%s %s: got %d, want %d\n", op, what, got, want); bad = 1; }
}
#define TEXT2(x) #x
#define TEXT(x) TEXT2(x)
#define CHECK(ns, w) check_one(TEXT(SECONDARY), #ns, ns::run(), w * 4 + (1 SECONDARY 2))
#define PRIMARY ==
#define RESULT bool
#define GROUP ne
#define SECONDARY !=
#include "Inputs/selected-operator.inc"
#undef GROUP
#undef SECONDARY
#undef PRIMARY
#undef RESULT
#define PRIMARY <=>
#define RESULT std::strong_ordering
#define GROUP lt
#define SECONDARY <
#include "Inputs/selected-operator.inc"
#undef GROUP
#undef SECONDARY
#define GROUP le
#define SECONDARY <=
#include "Inputs/selected-operator.inc"
#undef GROUP
#undef SECONDARY
#define GROUP gt
#define SECONDARY >
#include "Inputs/selected-operator.inc"
#undef GROUP
#undef SECONDARY
#define GROUP ge
#define SECONDARY >=
#include "Inputs/selected-operator.inc"
#undef GROUP
#undef SECONDARY
int main() {
  ne::check();
  lt::check();
  le::check();
  gt::check();
  ge::check();
  return bad;
}
