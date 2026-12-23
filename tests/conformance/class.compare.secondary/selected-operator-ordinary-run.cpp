// [class.compare.default]/1, [class.compare.secondary]/2: a comparison
// defaulted outside its class uses an `==` or `<=>` that only ordinary
// lookup at the `= default` finds (WP-5610). GCC agrees; clang 19 and 22 do
// argument-dependent lookup only and reject the definition.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 do only argument-dependent lookup for a comparison defaulted outside its class
//@ oracle: gcc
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
#include "Inputs/selected-operator-ordinary.inc"
#undef GROUP
#undef SECONDARY
#undef PRIMARY
#undef RESULT
#define PRIMARY <=>
#define RESULT std::strong_ordering
#define GROUP lt
#define SECONDARY <
#include "Inputs/selected-operator-ordinary.inc"
#undef GROUP
#undef SECONDARY
#define GROUP le
#define SECONDARY <=
#include "Inputs/selected-operator-ordinary.inc"
#undef GROUP
#undef SECONDARY
#define GROUP gt
#define SECONDARY >
#include "Inputs/selected-operator-ordinary.inc"
#undef GROUP
#undef SECONDARY
#define GROUP ge
#define SECONDARY >=
#include "Inputs/selected-operator-ordinary.inc"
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
