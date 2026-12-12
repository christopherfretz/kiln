// [cpp.rescan]: one definition, three expansions, three fates for one
// position: delivered, invoked, forwarded (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: per-expansion.record
#define ID(x) x
#define T(x) x
int a = T(1);
int b = T(ID)(2);
int c = ID(T(3));
