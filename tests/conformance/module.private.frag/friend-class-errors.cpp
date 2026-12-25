// [basic.lookup.argdep]/4.2, [module.reach]/3: without a function of its own
// the importer finds nothing for a class that the private module fragment
// defines (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: pvfr=Inputs/friend-class.cppm
//@ diag: 16:9 error "use of undeclared identifier 'g'"
//@ diag: 17:9 error "use of undeclared identifier 'g'"
//@ diag: 18:9 error "use of undeclared identifier 'g'"
//@ diag: 19:18 error "no member named 'g' in namespace 'hidden'"
//@ skip(clang): also suggests `tmpl::g`
import pvfr;

int found = g(inst::make()) + call(inst::make());

int a = g(declared::make());
int b = g(hidden::make());
int c = g(tmpl::make());
int d = (hidden::g)(hidden::make());
