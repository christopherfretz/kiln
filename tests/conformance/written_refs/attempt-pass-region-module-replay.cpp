// attempt-pass-region-module-image.cpp's unit replayed by the importer
// (WP-5001, spec/ast.md §18.14.12): the importer records the unit's keys,
// failed regions and passes by parsing it; the same golden (the two files
// keep their code on the same lines).
//
//
//
//
//
//@ module: attempt_pass_region_mod=Inputs/attempt_pass_region_mod.cppm
//@ written-refs: attempt-pass-region-module.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
//
import attempt_pass_region_mod;
namespace rm { int g(K, long); int h(K); int g(J, unsigned); }
int xp = fp<rm::K>(nullptr);
int xt = ft<rm::K>(0L);
int xr = fr<rm::J>(0L);
