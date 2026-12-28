// Limit of the candidate set (spec/ast.md §18.13.11 "Limits", WP-6193): a
// function that is not exported, befriended by an exported class of a
// module. clang 22 finds it ([basic.lookup.argdep]/4.2), and g++ 14 and 16.1
// try it; clang 19 and kiln do not, and the row has no mark. The golden is
// written by hand: it is the dump with the mark the row should have
// (`--update` would remove it).
//@ std: c++20
//@ module: m=Inputs/call_candidates_limit_friend.cppm
//@ written-refs: call-candidates-limit-module-friend.refs
//@ xfail(kiln): WP-6193 the set has no `incomplete:unsearched`
import m;
int touch(...);
constexpr int x = sizeof(touch((q::E *)0, 1));
int main() { int (*volatile p)() = probe; return p ? 50 : 7; }
