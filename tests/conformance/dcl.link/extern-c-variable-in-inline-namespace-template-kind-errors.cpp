// [basic.scope.scope]/4, [basic.link]/11: a block-scope variable declaration in
// a template conflicts with an enumerator of its namespace, also where an inline
// namespace declares the extern "C" variable of that name. WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:42 error "redefinition of 'h' as different kind of symbol"
//@ diag: 15:70 note "in instantiation of function template specialization 'a::k<int>' requested here"
//@ diag: 14:8 note "previous definition is here"
//@ skip(clang): clang's note names the variable of the inline namespace
namespace a {
inline namespace i { extern "C" void f() { extern int h; } extern "C" int h; }
}
namespace a {
enum { h };
template <class T> int k(T) { extern int h; return h; } template int k(int);
}
