// [temp.inst]/2: after-block-declaration-late-refs.cpp where nothing completes
// `Holder<int>`: no friend is in the chain, and the last declaration redeclares
// the block-scope one directly. WP-6014.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 11 warning "is not defined"
//@ diag: 12 note "used here"
//@ written-refs: after-block-declaration-late-uncompleted-refs.refs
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
namespace depot { struct Item { int v; }; }
constexpr int pick = sizeof(accept(depot::Item{}));
constexpr int ready(Token);
int late = ready(Token{});
