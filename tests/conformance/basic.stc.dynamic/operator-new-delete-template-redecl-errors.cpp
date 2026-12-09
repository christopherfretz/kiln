// [basic.def.odr], [basic.stc.dynamic.allocation],
// [basic.stc.dynamic.deallocation], [except.spec], [dcl.fct.default]:
// redeclarations of global allocation and deallocation function templates link
// into one redeclaration chain and diagnose redefinition, duplicate default
// template arguments, exception-specification mismatches, and added default
// function arguments (WP-4813).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 22:26 error "redefinition of 'operator new'"
//@ diag: 21:26 note "previous definition is here"
//@ diag: 26:21 error "template parameter redefines default argument"
//@ diag: 25:21 note "previous default template argument defined here"
//@ diag: 30:25 error "exception specification in declaration does not match previous declaration"
//@ diag: 29:25 note "previous declaration is here"
//@ diag: 34:69 error "default arguments cannot be added to a function template that has already been declared"
//@ diag: 33:26 note "previous template declaration is here"
using size_t = decltype(sizeof(0));

struct Redef {};
template <class T> void* operator new(size_t n, Redef, T) { return ::operator new(n); }
template <class T> void* operator new(size_t n, Redef, T) { return ::operator new(n); }

struct DupDefaultTarg {};
template <class T = int> void* operator new(size_t n, DupDefaultTarg, T);
template <class T = long> void* operator new(size_t n, DupDefaultTarg, T);

struct ExcMismatch {};
template <class T> void operator delete(void* p, ExcMismatch, T);
template <class T> void operator delete(void* p, ExcMismatch, T) noexcept(false);

struct AddedDefArg {};
template <class T> void* operator new(size_t n, AddedDefArg, T, int);
template <class T> void* operator new(size_t n, AddedDefArg, T, int = 0);
