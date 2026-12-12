// [cpp.rescan]: a parameter naming a function-like macro is `invoked` on
// rescan. When the raw tokens of a pasted parameter form an invocation,
// the first token names it (`invoked`); when the first token is received,
// `count` also counts the copies the rescan substituted
// (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: invoked.record
#define ID(x) x
#define APPLY(f, v) f(v)
#define RAW(x, y) x ## y
int a = APPLY(ID, 1);
int b = RAW(ID(2),);
int c = RAW(- ID(3),);
