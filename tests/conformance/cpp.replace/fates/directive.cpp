// [cpp.cond]/10: `#if V` expands `V` in the condition; its name is the
// invocation and its replacement `1` is consumed by the directive
// (spec/pp.md "Fates", KM-1 case 11).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: directive.record
#define V 1
#if V
int x;
#endif
