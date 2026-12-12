// A failed `Deduction` key committed in a module unit before a definition of
// the function template its lookup finds, repeated by the importer after it
// (WP-4985, spec/ast.md §18.14.12): the declaration image carries the unit's
// rows unchanged, and the importer's repeat reaches the definition, which
// compares equal modulo redeclaration identity, so the key is not diverged
// (attempt-redecl-repeat-module-replay.cpp has the same golden).
//@ module: attempt_redecl_mod=Inputs/attempt_redecl_mod.cppm
//@ two-step
//@ written-refs: attempt-redecl-repeat-module.refs
//@ args: -fkiln-written-ref-keys -fkiln-bmi-image
//@ std: c++20
import attempt_redecl_mod;
bool a2 = probe<rm::K>(0);
