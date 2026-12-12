// [cpp.replace.general]/12: `M(S{1, 2})` has too many arguments; error
// recovery regroups them, so where the written tokens went is not
// recorded exactly: their fates end with unrecorded
// (spec/pp.md "Fates", KM-1 case 14).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:14 error "too many arguments provided to function-like macro invocation"
//@ diag: 13:9 note "macro 'M' defined here"
//@ diag: 15:7 note "parentheses are required around macro argument containing braced initializer list"
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: regrouped.record
#define M(x) x
struct S { int a, b; };
S s = M(S{1, 2});
