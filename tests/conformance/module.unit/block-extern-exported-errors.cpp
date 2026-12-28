// [basic.link]/8 and /11: a block-scope declaration in an exported function of
// another named module, or in an instantiation of its function templates, is
// redeclared by the importer's declaration of the name, which is attached to
// the global module. So is one in the global module fragment. A friend
// conflicts with one only by its type. WP-5751.
//@ expect: compile-fail
//@ std: c++20
//@ module: be_e=Inputs/block-extern-exported.cppm
//@ strict-diags
//@ diag: 27:5 error "declaration of 'h1' in the global module follows declaration in module be_e"
//@ diag: 28:12 error "declaration of 'v1' in the global module follows declaration in module be_e"
//@ diag: 29:6 error "redefinition of 'v2' with a different type: 'long' vs 'int'"
//@ diag: 30:11 error "redefinition of 'kind' as different kind of symbol"
//@ diag: 31:24 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 32:16 error "declaration of 'blk' in the global module follows declaration in module be_e"
//@ diag: 33:20 error "declaration of 'g1' in the global module follows declaration in module be_e"
//@ diag: 35:6 error "declaration of 't1' in the global module follows declaration in module be_e"
//@ diag: 36:13 error "redeclaration of 'tv' with a different type: 'long' vs 'int'"
//@ diag: 39:5 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 40:12 error "redeclaration of 'gv' with a different type: 'int' vs 'long'"
//@ diag: 42:20 error "declaration of 'hi' in the global module follows declaration in module be_e"
//@ diag: 43:13 error "redeclaration of 'lv' with a different type: 'long' vs 'int'"
//@ diag: 44:13 error "redeclaration of 'iv' with a different type: 'long' vs 'int'"
//@ diag: 46:13 error "redeclaration of 'xv' with a different type: 'long' vs 'int'"
//@ diag: 49:5 error "declaration of 'tw' in the global module follows declaration in module be_e"
import be_e;
int h1(int);
extern int v1;
long v2;
namespace kind {}
struct S { friend long fr(int); friend int same(int); };
void b() { int blk(int); }
namespace ns { int g1(int); }
static_assert(f(1) == 1);
long t1(int);
extern long tv;
void c() { int ok(int); }
Ok<int> o;
int gm(int);
extern int gv;
static_assert(user(1) == 1 && lambda(1) == 1);
namespace ns { int hi(int); }
extern long lv;
extern long iv;
template struct Explicit<int>;
extern long xv;
Twice<int> twice;
template struct Twice<int>;
int tw(int);
