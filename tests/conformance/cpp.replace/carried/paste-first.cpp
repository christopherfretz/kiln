// [cpp.concat]: a `##` chain answers at its first operand: `pasted` when
// it is joined, else the first token copied; an empty first operand is
// `empty` (spec/pp.md "Carried fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: paste-first.record
#define CAT(a, b) a ## b
#define FIELD(n) int m_ ## n;
#define OBJ g ## 2
struct S { FIELD(x) FIELD(y) };
int CAT(g, 1) = 0;
int OBJ = 0;
int CAT(h, ) = 0;
int CAT(, k) = 0;
int z = CAT(+ g1, );
