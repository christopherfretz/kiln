// [cpp.subst]/1: a parameter used twice substitutes its argument twice, so
// the written `a` is delivered twice (spec/pp.md "Fates", KM-1 case 2).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: twice.record
#define TWICE(x) x + x
int g(int a) { return TWICE(a); }
