// [cpp.pragma]/1: '#pragma unused' emits multi-argument and interleaved
// syntax/semantic warnings in Clang's exact order (and does not deduplicate
// multiple warnings at the same '#pragma unused' line). WP-4162.
//@ expect: compile-ok
//@ args: -Wall -Wused-but-marked-unused
//@ strict-diags
//@ diag: 27:9 warning "undeclared variable 'tu_u1' used as an argument for '#pragma unused'"
//@ diag: 28:16 warning "expected '#pragma unused' argument to be a variable name"
//@ diag: 29:9 warning "undeclared variable 'tu_u2' used as an argument for '#pragma unused'"
//@ diag: 37:16 warning "expected '#pragma unused' argument to be a variable name"
//@ diag: 36:9 warning "undeclared variable 'in_f1' used as an argument for '#pragma unused'"
//@ diag: 36:9 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 38:9 warning "undeclared variable 'in_f2' used as an argument for '#pragma unused'"
//@ diag: 35:13 warning "unused variable 'kept_in_f'"
//@ diag: 45:9 warning "undeclared variable 'u1' used as an argument for '#pragma unused'"
//@ diag: 45:9 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 45:9 warning "'x' was marked unused but was used"
//@ diag: 45:9 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 45:9 warning "undeclared variable 'u2' used as an argument for '#pragma unused'"
//@ diag: 46:9 warning "'x' was marked unused but was used"
//@ diag: 46:9 warning "'x' was marked unused but was used"
//@ diag: 47:16 warning "expected '#pragma unused' argument to be a variable name"
//@ diag: 48:9 warning "undeclared variable 'u3' used as an argument for '#pragma unused'"
//@ diag: 49:13 warning "'y' was marked unused but was used"
void fn_not_var() {}
struct TypeNotVar {};
#pragma unused(tu_u1)
#pragma unused()
#pragma unused(tu_u2)

struct S {
    int m;
    void method() {
        int ok = 1;
        int kept_in_f = 2;
#pragma unused(in_f1, m, ok)
#pragma unused()
#pragma unused(in_f2)
    }
};

void f(int x, int y) {
    int a = x;
    (void)a;
#pragma unused(u1, fn_not_var, x, TypeNotVar, u2, y)
#pragma unused(x, x)
#pragma unused()
#pragma unused(u3)
    int b = y;
    (void)b;
}
