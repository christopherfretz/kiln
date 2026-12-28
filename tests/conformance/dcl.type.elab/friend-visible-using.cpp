// [module.reach], [dcl.type.elab]. Only the exported using-declaration is visible in the importer.
//@ expect: compile-fail
//@ std: c++20
//@ xfail(kiln): WP-6279 F26 follow-up, a non-exported using-declaration hides the typedef-name in the importer
//@ module: m=Inputs/friend-visible-using.cppm
//@ two-step
//@ diag: 9:39 error "typedef 'S' cannot be referenced with the 'struct' specifier"
import m;
namespace d { class K { friend struct S; int k; }; }
