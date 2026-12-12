// [class.access]/7, [expr.prim.req], [dcl.attr.deprecated]: variable
// initializers delay access checks across enclosing lambda bodies (matching
// clang 19 and 22), while requires-expression bodies check access immediately
// before subsequent initializer diagnostics; paired delayed deprecation and
// access diagnostics flush in recording order.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 44:43 error "too few arguments to function call, expected 2, have 1"
//@ diag: 42:48 note "'k' declared here"
//@ diag: 44:24 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
//@ diag: 44:38 error "'k' is a private member of 'W'"
//@ diag: 42:48 note "declared private here"
//@ diag: 45:54 error "too few arguments to function call, expected 2, have 1"
//@ diag: 42:48 note "'k' declared here"
//@ diag: 45:35 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
//@ diag: 45:49 error "'k' is a private member of 'W'"
//@ diag: 42:48 note "declared private here"
//@ diag: 46:47 error "too few arguments to function call, expected 2, have 1"
//@ diag: 42:48 note "'k' declared here"
//@ diag: 46:42 error "'k' is a private member of 'W'"
//@ diag: 42:48 note "declared private here"
//@ diag: 46:25 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
//@ diag: 47:23 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
//@ diag: 47:40 error "too few arguments to function call, expected 2, have 1"
//@ diag: 42:48 note "'k' declared here"
//@ diag: 47:35 error "'k' is a private member of 'W'"
//@ diag: 42:48 note "declared private here"
//@ diag: 50:13 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
//@ diag: 50:19 warning "'d' is deprecated"
//@ diag: 49:3 note "'d' has been explicitly marked deprecated here"
//@ diag: 51:10 warning "'d' is deprecated"
//@ diag: 49:3 note "'d' has been explicitly marked deprecated here"
//@ diag: 51:19 error "'p' is a private member of 'W'"
//@ diag: 42:32 note "declared private here"
struct K {};
struct W { private: static int p(); static int k(const K &, int); };

int x = [] { return W::p(); }() + W::k(K{});
void g() { int y = [] { return W::p(); }() + W::k(K{}); (void)y; }
decltype([] { return W::p(); }()) z = W::k(K{});
int q = requires { W::p(); } + W::k(K{});

[[deprecated]] int d();
int i1 = W::p() + d();
int i2 = d() + W::p();
