// The operands of `^^` through a replayed module unit (WP-5560,
// spec/ast.md §18.4.1): the unit's entries and the importer's.
// reflect-operand-module-image.cpp has those of a module file's image.
//@ module: reflect_operand_mod=Inputs/reflect_operand_mod.cppm
//@ written-refs: reflect-operand-module.refs
//@ args: -freflection
//@ std: c++26
//@ skip(clang): clang does not implement P2996 reflection
import reflect_operand_mod;
constexpr info mf = ^^f, mv = ^^v, mn = ^^n, ma = ^^S::a, ms = ^^S, mt = ^^CT, mc = ^^C, mq = ^^n::x;
Values<pa<S>, pf<S>, pd<S>, pn<S>, ^^f> values;
static_assert(mf == hf && mv == hv && mn == hn && ma == ha && ms == hs && mt == ht && mc == hc && mq == hq);
