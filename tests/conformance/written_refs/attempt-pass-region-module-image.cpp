// A `Deduce`-step failure and pass split by a module unit (WP-5001,
// spec/ast.md §18.14.12): `fp<rm::K>`'s address fails in a parameter type
// in the unit and the importer's call passes after a new overload
// (diverged); `ft<rm::K>`'s address fails in the trailing return type in
// the unit and the importer only calls it (not diverged); `fr<rm::J>`'s
// call passes in the unit and the importer's call fails in a parameter
// type after an overload makes it ambiguous (diverged). The declaration
// image carries the failed regions and the passes
// (attempt-pass-region-module-replay.cpp has the same golden).
//@ module: attempt_pass_region_mod=Inputs/attempt_pass_region_mod.cppm
//@ two-step
//@ written-refs: attempt-pass-region-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import attempt_pass_region_mod;
namespace rm { int g(K, long); int h(K); int g(J, unsigned); }
int xp = fp<rm::K>(nullptr);
int xt = ft<rm::K>(0L);
int xr = fr<rm::J>(0L);
