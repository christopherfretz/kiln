// An unqualified friend redeclaration does not enter lookup (WP-3709), and
// [[nodiscard]] from an earlier declaration still merges across the chain and
// warns on discarded calls.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20
//@ diag: 11:12 warning "ignoring return value of function declared with 'nodiscard' attribute"

[[nodiscard]] int n();
struct S { friend int n(); };
void q() { n(); }
