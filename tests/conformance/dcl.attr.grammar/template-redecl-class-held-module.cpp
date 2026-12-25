// [dcl.align]/6, GNU `aligned`: the interface has classes with a member of a
// specialization, so its reader completes the specialization first. That has
// the alignment which the pattern's earlier declarations leave on the
// definition. spec/sema-templates.md "Attributes of a specialization"
// (WP-5800). crates/kiln_driver/tests/redecl_attrs_image.rs reads the same
// module from a declaration image.
//@ expect: compile-ok
//@ std: c++20
//@ module: template_redecl_held=Inputs/template-redecl-held.cppm
import template_redecl_held;
static_assert(sizeof(HeldFirst) == 128 && sizeof(First<int>) == 64);
static_assert(sizeof(HeldStrictFirst) == 128 && sizeof(StrictFirst<int>) == 64);
static_assert(sizeof(HeldStrictLast) == 128 && sizeof(StrictLast<int>) == 64);
static_assert(sizeof(HeldDepFirst) == 16 && sizeof(DepFirst<int>) == 8);
static_assert(sizeof(HeldDepLast) == 16 && sizeof(DepLast<int>) == 8);
static_assert(sizeof(BareFirst<int>) == 16 && alignof(BareFirst<int>) == 16);
static_assert(sizeof(HeldBareFirst) == 32);
static_assert(sizeof(BadMember<int>) == 8 && sizeof(BadPower<int>) == 8);
static_assert(sizeof(BadType<int>) == 8 && sizeof(HeldBad) == 28);
static_assert(sizeof(HeldBadThenGood) == 128 && sizeof(BadThenGood<int>) == 64);
static_assert(sizeof(First<long>) == 64 && sizeof(DepLast<long>) == 16);
#pragma clang diagnostic ignored "-Wgnu-alignof-expression"
static_assert(alignof(var<int>) == 64 && alignof(var_later<int>) == 4);
static_assert(alignof(S::member<int>) == 64);
