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
// Through a nested macro: tokens that left two arguments at any level.
#define P1(a, b) W(a) b
#define P2(a, b) a W(b)
#define Q2(a, b) W(b) a
bool n1 = R{}.P1(operator, ==)(R{});
bool n2 = R{}.P2(operator, ==)(R{});
bool n3 = R{}.Q2(==, operator)(R{});
// An empty expansion between a token and the edge of its argument is
// text that is not the name.
#define E0
#define EF(x)
bool o1 = R{}.W(operator EF(junk)) ==(R{});
bool o2 = R{}.operator W(EF(junk) ==)(R{});
bool o3 = R{}.W(EF(junk) operator) ==(R{});
bool o4 = R{}.W(operator E0) ==(R{});
bool o5 = R{}.W(OP EF(junk)) ==(R{});
// Still exact: only blanks between the tokens and their argument's edges.
bool o6 = R{}.W( operator /**/) ==(R{});
bool o7 = R{}.W(OP) ==(R{});
// A later argument: the comma before it is its edge. A comment there is
// not read backwards, so the name fails closed.
#define M2(o, x) o.operator x
bool o8 = M2(R{}, ==)(R{});
bool o9 = M2(R{}, /**/ ==)(R{});
