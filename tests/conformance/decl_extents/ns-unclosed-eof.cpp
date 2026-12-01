// The declaration-extent table (spec/ast.md §19.4, WP-3875): an
// unclosed namespace at EOF has `rbrace == None` and dumps `rbrace=none`.
//@ expect: compile-fail
//@ decl-extents: ns-unclosed-eof.extents
namespace unclosed {
int x = 1;
