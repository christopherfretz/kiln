// [cpp.pragma]/1: '#pragma weak' macro-expands its operands (matching clang's
// PragmaWeakHandler). WP-4072.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 16:14 warning "expected identifier in '#pragma weak' - ignored"
//@ diag: 9:12 note "expanded from macro 'P2'"
//@ diag: 21:14 warning "weak identifier 'ghost' never declared"
//@ diag: 14:15 note "expanded from macro 'GHOST'"
#define P2 2
#define NAME weak_fn
#define ALIAS weak_alias
#define TARGET real_fn
#define EQ =
#define GHOST ghost

#pragma weak P2
#pragma weak NAME
extern "C" void weak_fn() {}
#pragma weak ALIAS EQ TARGET
extern "C" void real_fn() {}
#pragma weak GHOST
