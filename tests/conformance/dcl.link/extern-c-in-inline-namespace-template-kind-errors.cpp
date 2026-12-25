//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang rejects the namespaces already, and the others at another place
//@ diag: 33:36 error "redefinition of 'h1' as different kind of symbol"
//@ diag: 34:14 note "in instantiation of function template specialization 'a::k1<int>' requested here"
//@ diag: 27:10 note "previous definition is here"
//@ diag: 35:36 error "redefinition of 'h2' as different kind of symbol"
//@ diag: 28:5 note "previous definition is here"
//@ diag: 37:36 error "redefinition of 'h3' as different kind of symbol"
//@ diag: 38:14 note "in instantiation of function template specialization 'a::k3<int>' requested here"
//@ diag: 29:27 note "previous definition is here"
//@ diag: 39:36 error "redefinition of 'h4' as different kind of symbol"
//@ diag: 40:14 note "in instantiation of function template specialization 'a::k4<int>' requested here"
//@ diag: 30:11 note "previous definition is here"
//@ diag: 41:37 error "redefinition of 'h5' as different kind of symbol"
//@ diag: 41:57 note "in instantiation of function template specialization 'a::k5(int)::("
//@ diag: 31:8 note "previous definition is here"
//@ diag: 42:43 error "redefinition of 'v1' as different kind of symbol"
//@ diag: 43:14 note "in instantiation of function template specialization 'a::k6<int>' requested here"
//@ diag: 32:11 note "previous definition is here"
// [basic.scope.scope]/4, [dcl.meaning.general]/3.5: a block-scope declaration in
// a template conflicts with an entity of another kind of its namespace, also
// where an inline namespace declares the extern "C" one of that name. WP-6270.
namespace a {
inline namespace i { extern "C" void f() { int h1(int), h2(int), h3(int), h4(int), h5(int); extern int v1; }
extern "C" int h1(int), h2(int), h3(int), h4(int), h5(int), v1; }
enum E { h1 };
int h2;
template <class T> struct h3;
namespace h4 {}
enum { h5 };
namespace v1 {}
template <class T> int k1(T) { int h1(int); return 0; }
template int k1(int);
template <class T> int k2(T) { int h2(int); return 0; }
template int k2(int);
template <class T> int k3(T) { int h3(int); return 0; }
template int k3(int);
template <class T> int k4(T) { int h4(int); return 0; }
template int k4(int);
int k5(int) { return [](auto) { int h5(int); return 0; }(0); }
template <class T> int k6(T) { extern int v1; return 0; }
template int k6(int);
}
