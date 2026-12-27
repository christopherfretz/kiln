// export-block-scope-image.cpp's unit replayed by the importer (spec/ast.md
// §18.16, WP-5997): the same golden (the two files keep their code on the
// same lines).
//
//@ module: export_block_scope=Inputs/export_block_scope_mod.cppm
//@ written-refs: export-block-scope.refs
//@ args: -fkiln-written-refs --target=aarch64-unknown-linux-gnu
//@ std: c++20
//
import export_block_scope;
B Q::q() { B b; return b; }
int use(P<int> p) { p.f(0); return g(1); }
