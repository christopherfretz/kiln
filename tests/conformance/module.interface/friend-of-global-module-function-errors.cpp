// [basic.link]/11, [module.unit]/7: a friend declaration in a module's purview
// is attached to the module, so it does not redeclare a function of the global
// module fragment. One in a linkage specification does (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): clang 19 and 22 accept the friend declarations and refuse `int probe();` in their place
//@ diag: 17:23 error "declaration of 'probe' in module m follows declaration in the global module"
//@ diag: 14:5 note "previous declaration is here"
//@ diag: 18:47 error "declaration of 'tmpl' in module m follows declaration in the global module"
//@ diag: 15:5 note "previous declaration is here"
//@ args: -x c++-module
module;
int probe();
int tmpl(), fine();
export module m;
struct K { friend int probe(); };
template <class T> struct L { L(); friend int tmpl(); };
extern "C++" { struct M { friend int fine(); }; }
L<int> *unused;
int n = sizeof(L<int>);
