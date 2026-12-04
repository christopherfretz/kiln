// [module.interface]: redeclarations in export blocks and single-declaration exports.
//@ std: c++20
//@ strict-diags
//@ args: -fkiln-written-ref-keys
//@ written-refs: spec-redecl-transparent-export.refs
//@ module: redecl_exports=Inputs/spec-redecl-transparent-export.cppm
import redecl_exports;
static_assert(n::block(Arg{}) == 7 && n::singleton(Arg{}) == 7);
