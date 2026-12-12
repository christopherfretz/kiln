// [cpp.rescan]: a copy collected as an argument on rescan, or left in an
// outer invocation's pre-expanded argument, is `forwarded`; the uses of that
// parameter answer for it, one level at a time. An argument no use
// substitutes is `dropped` (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: forwarded.record
#define ID(x) x
#define FWD(x) ID(x)
#define IGN(x)
#define FI(x) IGN(x)
int k = FWD(1);
int m = ID(FWD(2));
int n = 3 FI(q);
