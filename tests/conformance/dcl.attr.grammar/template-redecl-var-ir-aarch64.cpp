// [temp.spec.general], GNU variable attributes: a specialization of a
// variable template has the attributes of the first declaration of its
// pattern; that of a member variable template also those of the definition.
// spec/sema-templates.md "Attributes of a specialization" (WP-5800).
//@ expect: ir
//@ std: c++20
//@ args: --target=aarch64-unknown-linux-gnu
#include "Inputs/template-redecl-vars.h"
#include "Inputs/template-redecl-vars-use.h"
