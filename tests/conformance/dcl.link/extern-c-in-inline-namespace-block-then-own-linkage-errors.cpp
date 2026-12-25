//@ expect: compile-fail
//@ strict-diags
//@ diag: 12:16 error "declaration of 'h' has a different language linkage"
//@ diag: 11:15 note "previous declaration is here"
//@ diag: 18:16 error "declaration of 'v' has a different language linkage"
//@ diag: 17:22 note "previous declaration is here"
// [dcl.link]/5, [basic.link]/8: the declaration of the namespace redeclares what
// its block declared, also beside an inline namespace's of the name. WP-6270.
namespace a {
inline namespace i { int h(int); }
int g() { int h(int); return h(1); }
extern "C" int h(int);
}

namespace b {
inline namespace i { extern int v; }
int g() { extern int v; return v; }
extern "C" int v;
}
