// [cpp.rescan]/1: the argument `G` of `CALL(G)` is copied twice; the
// first copy names the invocation `G(1)` on rescan, the second is
// delivered (spec/pp.md "Fates", KM-1 case 7).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: invoked.record
int G;
#define G(n) (n)
#define CALL(f) f(1) + f
int w = CALL(G);
