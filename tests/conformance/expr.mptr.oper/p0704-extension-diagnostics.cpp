// [expr.mptr.oper]/6: the pre-C++20 extension is silent by default and
// follows the warning mapping at a direct use.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 13:27 warning "invoking a pointer to a 'const &' member function on an rvalue is a C++20 extension"
//@ diag: 15:29 error "invoking a pointer to a 'const &' member function on an rvalue is a C++20 extension"
struct S { int f() const &; };
int direct() { return (S{}.*(&S::f))(); }

#pragma clang diagnostic push
#pragma clang diagnostic warning "-Wc++20-extensions"
int warned() { return (S{}.*(&S::f))(); }
#pragma clang diagnostic error "-Wc++20-extensions"
int promoted() { return (S{}.*(&S::f))(); }
#pragma clang diagnostic pop
