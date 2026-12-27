// [dcl.fct.default]/7: a default argument cannot odr-use a local variable,
// also where the function or lambda is declared in an unevaluated operand: the
// default argument is evaluated where it is used. A constant that is read, and
// a variable in an unevaluated operand of the default argument, are not
// odr-used (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Wno-gnu-statement-expression
//@ diag: 18:32 error "default argument references local variable 's' of enclosing function"
//@ diag: 19:32 error "default argument references local variable 'n' of enclosing function"
//@ diag: 20:39 error "default argument references local variable 'c' of enclosing function"
//@ diag: 21:38 error "default argument references local variable 's' of enclosing function"
void function() {
    static int s;
    int n = 0;
    const int c = 1;
    auto a = sizeof([](int x = s) { return x; }(1));
    auto b = sizeof([](int x = n) { return x; }(1));
    auto d = sizeof([](const int &x = c) { return x; }());
    auto e = sizeof(({ int h(int x = s); h(1); }));
    auto f = sizeof([](int x = c) { return x; }());
    auto g = sizeof([](int x = sizeof(s) + sizeof(n)) { return x; }());
}
