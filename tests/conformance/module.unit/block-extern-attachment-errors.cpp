// [module.unit]/7, [basic.link]/11 (WP-4397): a block-scope `extern` in a
// named module's purview is attached to that module and cannot redeclare an
// entity previously declared in the global module fragment, nor can a purview
// declaration redeclare an entity introduced by a GMF block-scope `extern`.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 18:32 error "declaration of 'gv' in module m3 follows declaration in the global module"
//@ diag: 14:12 note "previous declaration is here"
//@ diag: 18:47 error "declaration of 'gf' in module m3 follows declaration in the global module"
//@ diag: 15:5 note "previous declaration is here"
//@ diag: 19:12 error "declaration of 'gmf_v' in module m3 follows declaration in the global module"
//@ diag: 16:34 note "previous declaration is here"
module;
extern int gv;
int gf();
inline int gmf_fn() { extern int gmf_v; return gmf_v; }
export module m3;
export int use3() { extern int gv; extern int gf(); return gv + gf(); }
export int gmf_v = 1;
