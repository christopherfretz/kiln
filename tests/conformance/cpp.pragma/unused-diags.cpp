// [cpp.pragma]/1: '#pragma unused' syntax and semantic warnings. WP-4111.
//@ expect: compile-ok
//@ args: -Wall
//@ strict-diags
//@ diag: 21:17 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 27:13 warning "undeclared variable 'missing_var' used as an argument for '#pragma unused'"
//@ diag: 28:13 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 29:13 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 30:20 warning "expected '#pragma unused' argument to be a variable name"
//@ diag: 31:19 warning "missing '(' after '#pragma unused' - ignoring"
//@ diag: 32:22 warning "expected '#pragma unused' argument to be a variable name"
//@ diag: 33:22 warning "expected ')' or ',' in '#pragma unused'"
//@ diag: 34:23 warning "extra tokens at end of '#pragma unused' - ignored"
//@ diag: 37:13 warning "only variables can be arguments to '#pragma unused'"
//@ diag: 36:10 warning "unused variable '[bx, by]'"
void fn_not_var() {}
struct TypeNotVar {};
struct S {
    int m;
    void method() {
        #pragma unused(m)
    }
};
void f() {
    int a = 1;
    #pragma unused(a)
    #pragma unused(missing_var)
    #pragma unused(fn_not_var)
    #pragma unused(TypeNotVar)
    #pragma unused()
    #pragma unused
    #pragma unused(a,)
    #pragma unused(a extra)
    #pragma unused(a) extra
    int arr[2] = {1, 2};
    auto [bx, by] = arr;
    #pragma unused(bx)
}
