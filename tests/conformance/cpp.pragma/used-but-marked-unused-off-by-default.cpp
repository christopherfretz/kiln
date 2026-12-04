// [cpp.pragma]/1: -Wused-but-marked-unused is off by default and not enabled
// by -Wall -Wextra. WP-4162.
//@ expect: compile-ok
//@ args: -Wall -Wextra
//@ strict-diags
void f(int x) {
    int a = x;
#pragma unused(x)
    int b = x;
    (void)a;
    (void)b;
}

__attribute__((unused)) static void helper() {}
void g() { helper(); }
