// The written-reference table (spec/ast.md §18.4) for a block-scope declaration
// in a namespace whose extern "C" declaration of the function (variable) follows
// one in a block of another namespace: all three declare one entity
// ([dcl.link]/6), so the block-scope declaration has a row, which names it by
// its first declaration as the row of the namespace's one does. WP-6270.
//@ written-refs: block-extern-c-after-unrelated-block.refs
extern "C" void f() { int h(int); extern int v; }
namespace a {
extern "C" int h(int), v;
int g() { int h(int); extern int v; return h(v); }
}
