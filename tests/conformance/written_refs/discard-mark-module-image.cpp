// Discarded-only marks through a module image (spec/ast.md §18.14.13): the
// image does not carry the use graph yet, so the importer shows the unit's
// partial-match key `W<S, int *, int>` with no mark (fail closed), while
// the unit's own dump marks it (discard-mark-module-unit.cpp).
//@ module: discard_mark_mod=Inputs/discard_mark_mod.cppm
//@ two-step
//@ written-refs: discard-mark-module-image.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import discard_mark_mod;
int x;
