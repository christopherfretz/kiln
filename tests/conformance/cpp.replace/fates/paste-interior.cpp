// [cpp.concat]/2: only the first token of `a + L::v` is an operand of
// `k_##x`; the rest of the argument is copied as it is, so `a` is
// pasted and `L` and `v` are delivered (spec/pp.md "Fates", KM-1 case 6).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: paste-interior.record
int k_a;
struct L { static const int v = 1; };
#define TAIL(x) k_##x
int z = TAIL(a + L::v);
