//@ pch: Inputs/pattern_friend_later_linkage.h
// spec/ast.md §4.4 (WP-5134): the friends of the precompiled header's
// class templates key `n::fresh` and `cfresh`; the unit's later `static`
// and `extern "C"` definitions keep their internal and C language linkage
// through the restored snapshot.
namespace n { static void fresh(int) {} }
extern "C" void cfresh(int) {}
void g() { n::fresh(1); cfresh(2); }
