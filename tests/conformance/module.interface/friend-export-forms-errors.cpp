// An exported function of a module this unit does not import has to be imported,
// also when a friend declaration came before the `export`: the error does not
// say that it is not exported (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: fef=Inputs/friend-export-forms.cppm
//@ module: fef_user=Inputs/friend-export-forms-user.cppm
//@ diag: 10:20 error "declaration of 'g' must be imported from module 'fef' before it is required"
import fef_user;
int a = (exported::g)(make_exported());
