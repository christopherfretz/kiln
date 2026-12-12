// [cpp.subst]/1: a plain parameter use is delivered; `count` is the tokens
// the client received from it. A parameter used twice is two positions;
// an empty argument, or one that pre-expands to nothing, is `empty`
// (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: plain-empty.record
#define P(x) (x)
#define TWICE(x) x + x
#define MAYBE(x) x int
#define E
int a = 1, b = 2;
int p1 = P(a + b);
int p2 = TWICE(a);
MAYBE() i1 = 0;
MAYBE(const) i2 = 0;
MAYBE(E) i3 = 0;
