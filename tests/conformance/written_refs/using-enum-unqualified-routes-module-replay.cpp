// An importer's unqualified enumerator found through an imported `using enum`
// shadow has the route of its using-declaration twin on the next line, from a
// module image and from a replayed module (spec/ast.md §18.16.1, WP-5587).
//@ module: using_enum_routes_mod=Inputs/using_enum_routes_mod.cppm
//@ two-step
//@ written-refs: using-enum-unqualified-routes-module.refs
//@ args: -fkiln-written-refs -fno-kiln-bmi-image
//@ std: c++20
import using_enum_routes_mod;

namespace lib_e { int here() { return static_cast<int>(a); } }
namespace lib_d { int here() { return static_cast<int>(a); } }
int use_e() { return lib_e::own() + lib_e::tmpl(1) + lib_e::blk(); }
int use_d() { return lib_d::own() + lib_d::tmpl(1) + lib_d::blk(); }
