// Namespace-scope compound literals ([GNU]) whose elements call a
// `constexpr` function defined only after them (WP-5584): not a constant
// initializer where the literal is, and the later definition does not
// change that.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:19 error "initializer element is not a compile-time constant"
//@ diag: 15:39 error "initializer element is not a compile-time constant"
//@ diag: 16:31 error "initializer element is not a compile-time constant"
//@ diag: 17:26 error "initializer element is not a compile-time constant"
//@ diag: 18:36 error "initializer element is not a compile-time constant"
constexpr int f(int);
int *p1 = (int[]){f(0), 2};
const int *p2 = &(const int &)(int[]){f(0)}[0];
const int *p3 = (const int[]){f(0), 2};
static int *p4 = (int[]){f(0), 2};
int (&r)[2] = (int (&)[2])(int[2]){f(0), 2};
constexpr int f(int) { return 1; }
int *ok = (int[]){f(0), 2};
