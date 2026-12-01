// The written-reference table's operator-function-ids whose tokens are
// not one run of source text in one location space (spec/ast.md
// §18.2.1, WP-3866): `operator` and `==` in different files, an
// invocation that spells more than the name, and a name built by
// `__VA_OPT__` with text after it in the body. Such a row keeps a valid
// range, the name's first token, and is marked `inexact`; it never
// stretches across two spaces or over text that is not the name.
//@ std: c++26
//@ written-refs: operator-inexact.refs
#define W(x) x
#define OP operator
#define VA(...) __VA_OPT__(operator) ==
struct R { bool operator==(const R&) const = default; };
bool a = R{}.operator
#include "Inputs/opeq_tok.h"
(R{});
bool b = W(R{}.OP) == (R{});
bool c = R{}.VA(x)(R{});
bool d = R{}.OP /* between */ ==(R{});
