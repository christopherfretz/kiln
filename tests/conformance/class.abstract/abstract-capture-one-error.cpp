// [class.abstract]/3, [expr.prim.lambda.capture]: a copy of an object of an
// abstract class in a closure is one error, that of the capture; the
// constructor call that makes the member adds none, nor does the one that
// copies the closure into a variable before C++17 (WP-5869).
//@ std: c++14
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:17 error "by-copy capture of value of abstract type 'Z'"
//@ diag: 14:44 note "unimplemented pure virtual method 'f' in 'Z'"
//@ diag: 16:22 error "by-copy capture of value of abstract type 'Z'"
//@ diag: 17:26 error "allocating an object of abstract class type 'Z'"
//@ diag: 18:42 error "by-copy capture of value of abstract type 'const Z'"
//@ diag: 19:15 note "in instantiation of function template specialization 'c<Z>' requested here"
struct Z { Z(); Z(const Z &); virtual void f() const = 0; };
void a(Z &z) { [z] {}; }
void b(Z &z) { [=] { z.f(); }; }
void d(Z &z) { auto l = [x = z] {}; }
template <class T> void c(const T &z) { [z] {}; }
template void c(const Z &);
