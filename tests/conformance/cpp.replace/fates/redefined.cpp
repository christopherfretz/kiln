// [cpp.replace.general]/2, [cpp.scope]/1: each of two definitions of `V`
// is expanded once, so each replacement token has one fate
// (spec/pp.md "Fates", KM-1 case 12).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: redefined.record
int a, b;
#define V a
int x1 = V;
#undef V
#define V b
int x2 = V;
