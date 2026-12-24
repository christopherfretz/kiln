// An `export` block is no scope ([module.interface]/2): the routes of a unit
// read from its declaration image name the translation unit or namespace
// around it (spec/ast.md §18.16, WP-5997). export-block-scope-replay.cpp has
// the same golden.
//@ module: export_block_scope=Inputs/export_block_scope_mod.cppm
//@ two-step
//@ written-refs: export-block-scope.refs
//@ args: -fkiln-written-refs -fkiln-bmi-image --target=aarch64-unknown-linux-gnu
//@ std: c++20
import export_block_scope;
B Q::q() { B b; return b; }
int use(P<int> p) { p.f(0); return g(1); }
