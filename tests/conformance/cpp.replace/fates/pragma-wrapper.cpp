// [cpp.pragma.op]: `_Pragma` operands and parentheses carried through a
// wrapper macro (`DO(s)`), a nested wrapper (`W(DO(...))`), and
// stringized-then-pragma (`PRAG(x)`, `DO(STR(...))`) yield exact
// `directive` and `invoked` fates with zero unrecorded tokens (WP-4972).
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): a kiln dump option
//@ args: -fkiln-dump-pp-record=fates
//@ pp-record: pragma-wrapper.record
#define DO(s) _Pragma(s)
#define W(a) a
#define STR(x) #x
#define PRAG(x) _Pragma(#x)
DO("GCC diagnostic push")
W(DO("GCC diagnostic pop"))
PRAG(GCC diagnostic push)
DO(STR(GCC diagnostic pop))
int x;
