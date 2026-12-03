// [cpp.pragma]/1: -Werror=used-but-marked-unused promotes the warning to an
// error. WP-4162.
//@ expect: compile-fail
//@ args: -Werror=used-but-marked-unused
//@ strict-diags
//@ diag: 9:13 error "'x' was marked unused but was used"
void f(int x) {
#pragma unused(x)
    int y = x;
    (void)y;
}
