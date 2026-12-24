// [basic.link]/8, [class.friend]/4: the redeclaration chain of
// after-block-declaration-late-run.cpp as a stored dump (spec/ast.md §18.6). The
// friend of `Holder<int>` redeclares the block-scope declaration of the
// instantiated call operator, so the `redecl` row of the last declaration names
// that block-scope declaration, the first one of the function, not the friend.
// WP-6014.
//@ expect: compile-ok
//@ strict-diags
//@ written-refs: after-block-declaration-late-refs.refs
struct Token {};
inline constexpr auto run = [](auto) {
  constexpr int ready(Token);
  return __builtin_constant_p(ready(Token{})) ? 50 : 7;
};
constexpr int size = sizeof(run(1));
template <class T> struct Holder {
  friend constexpr int ready(Token) { return 1; }
};
int accept(...);
namespace shop { int accept(const Holder<int> &); }
namespace shop { struct Item { int v; }; }
constexpr int pick = sizeof(accept(shop::Item{}));
constexpr int ready(Token);
int late = ready(Token{});
