// The candidate set (spec/ast.md §18.13.11): a function that is not exported,
// befriended by an exported class of a module. The importer's call finds it by
// argument-dependent lookup ([basic.lookup.argdep]/4.2; WP-6193, WP-6408), as
// clang 22 and g++ 14 and 16.1 do; clang 19 does not.
//@ std: c++20
//@ module: m=Inputs/call_candidates_limit_friend.cppm
//@ written-refs: call-candidates-limit-module-friend.refs
import m;
int touch(...);
constexpr int x = sizeof(touch((q::E *)0, 1));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
// Exported at namespace scope too: the route is the namespace, not the class.
constexpr int y = sizeof(shown((q::E *)0));
