// [lex.phases]/1-2, [lex.trigraph], spec/ast.md §5.8 "Position" (WP-5556):
// a `)` right after a line splice starts at the splice, as every token
// does, and `??/` starts one where trigraphs are on.
//@ expect: compile-ok
//@ std: c++14
//@ args: -Wno-trigraphs
#define ID(c) c
static_assert(ID(__builtin_COLUMN()??/
) == 36, "");
static_assert(ID(__builtin_LINE()??/
) == 10, "");
static_assert(ID(__builtin_COLUMN()\
) == 36, "");
static_assert(ID(__builtin_COLUMN()??/
 ) == 2, "");
