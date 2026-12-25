// [basic.link]/11: an importer's declaration redeclares a function that a friend
// declaration in an exported class introduced, which is attached to the module;
// clang does the same (WP-6408).
//@ expect: compile-fail
//@ std: c++20
//@ module: foe=Inputs/friend-own-declaration.cppm
//@ diag: 9:5 error "declaration of 'g' in the global module follows declaration in module foe"
import foe;
int g(E &) { return 5; }
int main() { E e; return g(e); }
