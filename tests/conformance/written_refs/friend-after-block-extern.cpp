// The written-reference table (spec/ast.md §18.4) for a friend whose first
// declaration is at block scope ([basic.link]/8): the friend and the later
// definition redeclare that function, so both rows name it. WP-5751.
//@ written-refs: friend-after-block-extern.refs
void h() { extern int g(int); }
struct F { friend int g(int); };
int g(int) { return 3; }
