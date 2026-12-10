// [cpp.rescan]: a parameter forwarded into the middle of a nested
// invocation's argument (`G(1 + x)`). The forwarded answer names, as its
// `first`, the copy of the position's own token in that argument (the `a`,
// not the argument's first token `1`, which `G`'s `y` answers for), so an
// insertion in front of `x` is followed exactly (spec/pp.md "Carried
// fates", KM-4).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: forwarded-mid-argument.record
#define G(y) (y)
#define F(x) G(1 + x)
int a = 2;
int v = F(a);
