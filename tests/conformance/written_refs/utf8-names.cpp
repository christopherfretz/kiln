// The written-reference table's ranges of names spelled with non-ASCII
// characters ([lex.name]/1: an identifier is XID characters; spec/ast.md
// §18.2.1, WP-3866): a designator, an `__builtin_offsetof` member
// designator and a lambda capture are measured from the source text, and
// each range covers the whole name, never part of a UTF-8 character.
//@ written-refs: utf8-names.refs
struct S { int ことば; int x$y; };
constexpr S s{.ことば = 1, .x$y = 2};
static_assert(__builtin_offsetof(S, ことば) == 0);
static_assert(__builtin_offsetof(S, x$y) == sizeof(int));
int g() {
  int ü = 3;
  return [ü] { return ü; }();
}
