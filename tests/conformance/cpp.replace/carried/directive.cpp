// [cpp.cond], [cpp.pragma.op]: a copy consumed by `#if`, and `_Pragma`'s
// operand, are `directive` (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: directive.record
#define P2(x) x
#define PR(x) _Pragma(x)
#if P2(1)
int d;
#endif
PR("GCC diagnostic push")
PR("GCC diagnostic pop")
