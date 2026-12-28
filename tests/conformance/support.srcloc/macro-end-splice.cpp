// [lex.phases]/1-2, [lex.trigraph], spec/ast.md §5.8 "Position" (WP-5556):
// blanks (a vertical tab and a form feed among them) may stand between a
// `\` and the newline of a line splice, and `??/` starts none where
// trigraphs are off.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wno-trigraphs -Wno-backslash-newline-escape
#define ID(...) __VA_ARGS__
static_assert(ID(__builtin_COLUMN()\
) == 36);
static_assert(ID(__builtin_COLUMN() // ??/
) == 1);
static_assert(ID(__builtin_LINE() // ??/
) == 14);
