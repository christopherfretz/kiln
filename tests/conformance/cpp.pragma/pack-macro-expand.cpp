// [cpp.pragma]/1: '#pragma pack' and '_Pragma("pack(...)")' macro-expand
// their operands (parentheses, action, push/pop label, and alignment value),
// matching clang's PragmaPackHandler. WP-4057.
//@ expect: compile-ok
//@ strict-diags
#define P1 1
#define P2 2
#define P4 4
#define P0 0
#define EMPTY
#define PUSH push
#define POP pop
#define PUSH_2 push, 2
#define LP (push, lp_lbl, 2)
#define LBL my_lbl
#define A 2
#define B A
#define MAKE_PACK(x) push, mk_lbl, x
#define CAT(a, b) a##b
#define FN_LBL(x) 2

// 1. Macro alignment value and reset via 0 and empty macro.
#pragma pack(P2)
struct S_p2 { char c; int i; };
struct S_p2b { char c; int i; short s; };
static_assert(sizeof(S_p2) == 6 && alignof(S_p2) == 2);
static_assert(sizeof(S_p2b) == 8 && alignof(S_p2b) == 2);

#pragma pack(P0)
struct S_p0 { char c; int i; };
static_assert(sizeof(S_p0) == 8 && alignof(S_p0) == 4);

#pragma pack(P1)
struct S_p1 { char c; int i; };
static_assert(sizeof(S_p1) == 5 && alignof(S_p1) == 1);

#pragma pack(EMPTY)
struct S_empty { char c; int i; };
static_assert(sizeof(S_empty) == 8 && alignof(S_empty) == 4);

// 2. Macro expanding to action + comma + alignment value (`push, 2`).
#pragma pack(PUSH_2)
struct S_push2 { char c; int i; };
static_assert(sizeof(S_push2) == 6 && alignof(S_push2) == 2);
#pragma pack(POP)
struct S_after_pop { char c; int i; };
static_assert(sizeof(S_after_pop) == 8 && alignof(S_after_pop) == 4);

// 3. Macro expanding to the entire parenthesized clause.
#pragma pack LP
struct S_lp { char c; int i; };
static_assert(sizeof(S_lp) == 6 && alignof(S_lp) == 2);
#pragma pack(pop, lp_lbl)
struct S_after_lp { char c; int i; };
static_assert(sizeof(S_after_lp) == 8 && alignof(S_after_lp) == 4);

// 4. Macro label expansion on both push and pop.
#pragma pack(PUSH, LBL, P2)
struct S_lbl_push { char c; int i; };
static_assert(sizeof(S_lbl_push) == 6 && alignof(S_lbl_push) == 2);
#pragma pack(push, 1)
#pragma pack(pop, my_lbl)
struct S_lbl_pop_lit { char c; int i; };
static_assert(sizeof(S_lbl_pop_lit) == 8 && alignof(S_lbl_pop_lit) == 4);

#pragma pack(push, my_lbl, P2)
#pragma pack(push, 1)
#pragma pack(pop, LBL)
struct S_lbl_pop_mac { char c; int i; };
static_assert(sizeof(S_lbl_pop_mac) == 8 && alignof(S_lbl_pop_mac) == 4);

// Re-check that after #undef LBL, pop(LBL) does NOT match the earlier my_lbl.
#pragma pack(push, LBL, 2)
#pragma pack(push, 1)
#undef LBL
#pragma pack(pop, LBL)
struct S_lbl_still_1 { char c; int i; };
static_assert(sizeof(S_lbl_still_1) == 5 && alignof(S_lbl_still_1) == 1);
#pragma pack(pop, my_lbl)
struct S_lbl_restored { char c; int i; };
static_assert(sizeof(S_lbl_restored) == 8 && alignof(S_lbl_restored) == 4);
#define LBL my_lbl

// 5. Nested macros, function-like macros, token pasting, and unexpanded
//    function-like macro name used as label.
#pragma pack(MAKE_PACK(B))
struct S_nested { char c; int i; };
static_assert(sizeof(S_nested) == 6 && alignof(S_nested) == 2);
#pragma pack(pop, mk_lbl)

#pragma pack(CAT(pu, sh), CAT(0x, 2))
struct S_cat { char c; int i; };
static_assert(sizeof(S_cat) == 6 && alignof(S_cat) == 2);
#pragma pack(CAT(p, op))

#pragma pack(push, FN_LBL, P1)
struct S_fn_lbl { char c; int i; };
static_assert(sizeof(S_fn_lbl) == 5 && alignof(S_fn_lbl) == 1);
#pragma pack(pop, FN_LBL)

// 6. Undefined label identifier (kept as literal label).
#pragma pack(push, UNDEF_LBL, P1)
struct S_undef_lbl { char c; int i; };
static_assert(sizeof(S_undef_lbl) == 5 && alignof(S_undef_lbl) == 1);
#pragma pack(pop, UNDEF_LBL)

// 7. _Pragma("pack(...)") with macros.
_Pragma("pack(P2)")
struct S_op_p2 { char c; int i; };
static_assert(sizeof(S_op_p2) == 6 && alignof(S_op_p2) == 2);
_Pragma("pack()")

_Pragma("pack(push, LBL, P1)")
struct S_op_lbl { char c; int i; };
static_assert(sizeof(S_op_lbl) == 5 && alignof(S_op_lbl) == 1);
_Pragma("pack(pop, my_lbl)")
struct S_op_done { char c; int i; };
static_assert(sizeof(S_op_done) == 8 && alignof(S_op_done) == 4);
