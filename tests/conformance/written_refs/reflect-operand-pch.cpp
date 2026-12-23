// The operands of `^^` through a PCH snapshot (WP-5560, spec/ast.md
// §18.4.1): the restored entries, and the specializations made after it.
// reflect-operand-pch-include.cpp includes the prefix as text and has the
// same golden (the two files keep their code on the same lines).
//@ pch: Inputs/reflect_operand_pch.h
//@ written-refs: reflect-operand-pch.refs
//@ args: -freflection -fkiln-written-refs
//@ std: c++26
//@ skip(clang): clang does not implement P2996 reflection

constexpr info mf = ^^f, mv = ^^v, mn = ^^n, ma = ^^S::a, ms = ^^S, mt = ^^CT, mc = ^^C, mq = ^^n::x;
Values<pa<S>, pf<S>, pd<S>, pn<S>, ^^f> values;
static_assert(mf == hf && mv == hv && mn == hn && ma == ha && ms == hs && mt == ht && mc == hc && mq == hq);
