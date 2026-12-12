// attempt-redecl-repeat-module-image.cpp's unit replayed by the importer
// (WP-4985, spec/ast.md §18.14.12): the importer records the unit's rows by
// parsing it, and the repeat is not diverged; the same golden (the two files
// keep their code on the same lines).
//
//
//@ module: attempt_redecl_mod=Inputs/attempt_redecl_mod.cppm
//@ written-refs: attempt-redecl-repeat-module.refs
//@ args: -fkiln-written-ref-keys
//@ std: c++20
//
import attempt_redecl_mod;
bool a2 = probe<rm::K>(0);
