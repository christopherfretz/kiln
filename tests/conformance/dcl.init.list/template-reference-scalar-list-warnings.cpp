// [dcl.init.list]/3.9: the second pair of braces around a scalar is reported
// where a template is defined and again at its instantiation, at the inner `{`;
// a list with one pair is reported at neither, also when the reference makes a
// temporary from it (WP-6441).
//@ expect: compile-ok
//@ std: c++17
//@ strict-diags
//@ diag: 44:62 warning "too many braces around scalar initializer"
//@ diag: 45:58 warning "too many braces around scalar initializer"
//@ diag: 46:51 warning "too many braces around scalar initializer"
//@ diag: 47:50 warning "too many braces around scalar initializer"
//@ diag: 48:76 warning "too many braces around scalar initializer"
//@ diag: 50:67 warning "too many braces around scalar initializer"
//@ diag: 51:51 warning "too many braces around scalar initializer"
//@ diag: 51:52 warning "too many braces around scalar initializer"
//@ diag: 51:75 warning "too many braces around scalar initializer"
//@ diag: 51:76 warning "too many braces around scalar initializer"
//@ diag: 52:40 warning "too many braces around scalar initializer"
//@ diag: 44:62 warning "too many braces around scalar initializer"
//@ diag: 56:15 note "in instantiation of function template specialization 'e<int>' requested here"
//@ diag: 45:58 warning "too many braces around scalar initializer"
//@ diag: 57:15 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 46:51 warning "too many braces around scalar initializer"
//@ diag: 58:15 note "in instantiation of function template specialization 'g<int>' requested here"
//@ diag: 47:50 warning "too many braces around scalar initializer"
//@ diag: 59:15 note "in instantiation of function template specialization 'h<int>' requested here"
//@ diag: 48:76 warning "too many braces around scalar initializer"
//@ diag: 60:15 note "in instantiation of function template specialization 'j<int>' requested here"
//@ diag: 50:67 warning "too many braces around scalar initializer"
//@ diag: 62:15 note "in instantiation of function template specialization 'l<int>' requested here"
//@ diag: 51:51 warning "too many braces around scalar initializer"
//@ diag: 63:15 note "in instantiation of function template specialization 'm<int>' requested here"
//@ diag: 51:52 warning "too many braces around scalar initializer"
//@ diag: 51:75 warning "too many braces around scalar initializer"
//@ diag: 51:76 warning "too many braces around scalar initializer"
//@ diag: 52:40 warning "too many braces around scalar initializer"
//@ diag: 64:15 note "in instantiation of function template specialization 'n<int>' requested here"
struct BitField { int b : 5; };
struct A { const int &r; };
void take(const int &); void val(int);
template <class P> void a() { int i = 1; const long &r = {i}; }
template <class P> void b() { int i = 1, *p = &i; const int *const &r = {p}; }
template <class P> void d() { int i = 1; int k{i}; }
template <class P> void e() { BitField x{1}; const int &r = {{x.b}}; }
template <class P> void f() { int i = 1; const int &r = {{i}}; }
template <class P> void g() { int i = 1; int k = {{i}}; }
template <class P> void h() { int i = 1; A m = {{{i}}}; }
template <class P> void j() { int i = 1; void (*q)(const int &) = take; q({{i}}); }
template <class P> void k() { int i = 1; A m = {{i}}; }
template <class P> void l() { int i = 1; void (*q)(int) = val; q({{i}}); }
template <class P> void m() { int i = 1; int k = {{{i}}}; const int &r = {{{i}}}; }
template <class P> void n() { int k = {{1}}; }
template void a<int>();
template void b<int>();
template void d<int>();
template void e<int>();
template void f<int>();
template void g<int>();
template void h<int>();
template void j<int>();
template void k<int>();
template void l<int>();
template void m<int>();
template void n<int>();
