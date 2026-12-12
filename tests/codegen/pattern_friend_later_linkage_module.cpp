// [module.unit]/7, [basic.link]/3 (spec/ast.md §4.4, WP-5134): the
// interface's friends key `n::fresh` and `n::plain`, which the
// implementation unit declares attached to the module: the `static` one
// stays internal (`_ZN1nL5freshEi`), the other is the module's
// (`_ZN1nW20pattern_friend_later5plainEi`).
//@ module: pattern_friend_later=Inputs/pattern_friend_later_linkage.cppm
module pattern_friend_later;
namespace n { static void fresh(int) {} void plain(int) {} }
void g() { n::fresh(1); n::plain(2); }
