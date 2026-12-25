// [basic.lookup.argdep]/4.2, [over.match.best]: the friend of a reachable class
// is a candidate beside the importer's own function with the same parameters.
// The two are different functions, and the call is ambiguous (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: foe=Inputs/friend-own-declaration.cppm
//@ diag: 13:9 error "call to 'g' is ambiguous"
//@ skip(clang): clang 19 and 22 do not find the friend and call the importer's function
import foe;
int g(reachable::E &) { return 5; }

int own = (g)(reachable::make());
int a = g(reachable::make());
