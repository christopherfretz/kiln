// [expr.mptr.oper]/6, P0704R1: after C++17, only the compatibility
// group warns on directly calling a const & member on an rvalue.
//@ expect: compile-ok
//@ std: c++20
//@ args: -Wpre-c++20-compat-pedantic
//@ strict-diags
//@ diag: 9:27 warning "invoking a pointer to a 'const &' member function on an rvalue is incompatible with C++ standards before C++20"
struct S { int f() const &; };
int direct() { return (S{}.*(&S::f))(); }
