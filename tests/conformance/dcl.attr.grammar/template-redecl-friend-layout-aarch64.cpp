// [class.friend], [dcl.attr.grammar], GNU `packed` / `aligned`: the layout
// attributes on a friend declaration that is not the first of its class, where
// kiln and clang agree (the others: template-redecl-friend-layout-gxx-aarch64.cpp).
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: compile-ok
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#include "Inputs/template-redecl-friends.h"
