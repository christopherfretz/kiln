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
// Longer than the parser's recent-token window (32 tokens): inexact
// unless one token, whether or not the text is one run.
#define V(...) operator __VA_OPT__(decltype)(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)
struct C { operator int() const { return 0; } };
int e = C{}.V(x)();
int f = C{}.operator decltype(1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1)();
// Neighbouring tokens in different location spaces: an #include or a
// directive between them is not blank.
int g = C{}.operator decltype(
#include "Inputs/one_tok.h"
)();
int h = C{}.operator decltype(1
#include "Inputs/plus_tok.h"
1)();
#define Z 1
int i = C{}.operator decltype(
#define Z2 1
Z)();
int j = C{}.operator decltype(Z
#undef Z2
)();
// Tokens from two macro arguments: the invocation spells a comma, or
// the tokens in the other order.
#define P(a, b) a b
#define Q(a, b) b a
bool k = R{}.P(operator, ==)(R{});
bool l = R{}.Q(==, operator)(R{});
// One run within one argument stays exact.
bool m = R{}.W(operator ==)(R{});
