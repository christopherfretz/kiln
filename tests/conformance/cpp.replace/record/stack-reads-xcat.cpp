// [cpp.pragma], [cpp.pragma.op] (WP-3894): `push_macro`/`pop_macro` events
// carry reads for their operand expansions, enclosing outermost macro
// expansions (including argument pre-expansion such as `XCAT(PUSH_IF_, A)`),
// and unbound / uninvoked function-like identifiers (`Left`).
//@ expect: compile-ok
//@ args: -DA=1
//@ strict-diags
//@ pp-record: stack-reads-xcat.record
#define M 1
#pragma push_macro("M")
#define M 0
#define PUSH_IF_1 _Pragma("push_macro(\"M\")")
#define PUSH_IF_0
#define XCAT(a,b) CAT(a,b)
#define CAT(a,b) a##b
XCAT(PUSH_IF_, A)
#pragma pop_macro("M")
#if M
int yes;
#else
int no;
#endif
#define S "M"
#pragma push_macro(S)
#pragma pop_macro(S)
#define PS "push_macro(\"M\")"
_Pragma(PS)
#pragma pop_macro("M")
#undef A
#define PUSH_IF_A _Pragma("push_macro(\"M\")")
XCAT(PUSH_IF_, A)
#pragma pop_macro("M")
