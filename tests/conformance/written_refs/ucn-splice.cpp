// The written-reference table's ranges of names spelled with a
// universal-character-name or broken by a line splice ([lex.phases]/1.2,
// [lex.universal.char]; spec/ast.md §18.2.1, WP-3866): an
// `__builtin_offsetof` member designator and a lambda capture end where
// the lexer ends the identifier, past every `\u`, `\U`, `\N{...}` and
// backslash-newline, never at the first backslash.
//@ written-refs: ucn-splice.refs
struct S { int caf\u00e9; int a\
b; int x\N{LATIN SMALL LETTER E WITH ACUTE}y; int \U000000e9z; };
static_assert(__builtin_offsetof(S, caf\u00e9) == 0);
static_assert(__builtin_offsetof(S, a\
b) == sizeof(int));
static_assert(__builtin_offsetof(S, x\N{LATIN SMALL LETTER E WITH ACUTE}y) == 2 * sizeof(int));
static_assert(__builtin_offsetof(S, \U000000e9z) == 3 * sizeof(int));
int g() {
  int x\u00e9 = 1;
  int a\
b = 2;
  return [x\u00e9] { return xé; }() + [a\
b] { return ab; }();
}
