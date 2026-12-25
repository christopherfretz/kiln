// [module.interface]/1: an export-declaration establishes no scope. When `S` is
// re-entered for the initializer of `S::v`, its block is still entered, as a
// transparent scope, because the names of the range variables, which debug
// information holds, give the depth: `__range2`, as clang 19 and 22 name it,
// and `__range1` if the block were left out (WP-5997).
//@ expect: cfg
//@ args: -x c++-module
export module m;
export { struct S { static int v; }; }
int S::v = [] { int a[2] = {1, 2}, t = 0; for (int x : a) t += x; return t; }();
